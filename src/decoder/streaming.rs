//! Incremental shifted-window CCRLNC decoder.

use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use gfm::incremental::EchelonMode;

use crate::basis::SlidingEchelon;
use crate::protocol::{MAX_DECODING_WINDOW, fill_repair_coefficients, validate_raw_equation};
use crate::{
    BasisError, CauchyAllocator, CodingContext, DecoderError, Gf256, PacketEquation, PacketError,
    RecodedPacket, SourcePacket, SourceRepairPacket, SystematicPacket, ValidatedConfig,
};

use super::{DecoderEvent, DecoderEventRef, DecoderStatus, DecoderUpdate};

/// Fixed-capacity circular reorder buffer for symbols decoded ahead of
/// `next_delivery` within the active decoding window.
struct ReorderRing {
    slab: Vec<u8>,
    tags: Vec<Option<u64>>,
    capacity: usize,
    symbol_len: usize,
    count: usize,
}

impl ReorderRing {
    fn new(capacity: usize, symbol_len: usize) -> Self {
        let slab_len = capacity
            .checked_mul(symbol_len)
            .expect("validated reorder ring geometry fits in usize");
        Self {
            slab: vec![0u8; slab_len],
            tags: vec![None; capacity],
            capacity,
            symbol_len,
            count: 0,
        }
    }

    #[inline]
    fn slot(&self, sequence: u64) -> usize {
        (sequence % self.capacity as u64) as usize
    }

    #[cfg(test)]
    #[inline]
    fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[cfg(test)]
    fn contains(&self, sequence: u64) -> bool {
        self.tags[self.slot(sequence)] == Some(sequence)
    }

    fn insert_if_absent(&mut self, sequence: u64, payload: &[u8]) {
        debug_assert_eq!(payload.len(), self.symbol_len);
        let slot = self.slot(sequence);
        if self.tags[slot] == Some(sequence) {
            return;
        }
        debug_assert!(
            self.tags[slot].is_none(),
            "reorder ring slot collision within active decoding window"
        );
        let start = slot * self.symbol_len;
        self.slab[start..start + self.symbol_len].copy_from_slice(payload);
        self.tags[slot] = Some(sequence);
        self.count += 1;
    }

    fn remove(&mut self, sequence: u64) -> Option<&[u8]> {
        let slot = self.slot(sequence);
        if self.tags[slot] == Some(sequence) {
            self.tags[slot] = None;
            self.count -= 1;
            let start = slot * self.symbol_len;
            Some(&self.slab[start..start + self.symbol_len])
        } else {
            None
        }
    }

    fn next_present(&self, start: u64, limit: u64) -> Option<u64> {
        if self.count == 0 || start >= limit {
            return None;
        }
        if limit - start <= self.capacity as u64 {
            let mut candidate = start;
            while candidate < limit {
                if self.tags[self.slot(candidate)] == Some(candidate) {
                    return Some(candidate);
                }
                candidate += 1;
            }
            return None;
        }
        let mut best: Option<u64> = None;
        for &tag in &self.tags {
            if let Some(sequence) = tag
                && sequence >= start
                && sequence < limit
            {
                best = Some(best.map_or(sequence, |prev| prev.min(sequence)));
            }
        }
        best
    }
}

/// Streaming decoder backed by an aligned incremental forward-echelon basis.
pub struct IncrementalDecoder {
    config: ValidatedConfig,
    cauchy: CauchyAllocator,
    basis: SlidingEchelon,
    latest_endpoint: Option<u64>,
    next_delivery: Option<u64>,
    reorder: ReorderRing,
}

impl fmt::Debug for IncrementalDecoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IncrementalDecoder")
            .field("window_start", &self.basis.first_source())
            .field("rank", &self.basis.rank())
            .field("latest_endpoint", &self.latest_endpoint)
            .field("next_delivery", &self.next_delivery)
            .field("buffered_reorder", &self.reorder.count)
            .finish_non_exhaustive()
    }
}

impl IncrementalDecoder {
    /// Construct an empty decoder whose source stream begins at sequence zero.
    pub fn new(config: ValidatedConfig) -> Self {
        let cauchy = CauchyAllocator::new(&config);
        let basis = SlidingEchelon::new(
            0,
            config.decoding_window(),
            config.symbol_len(),
            EchelonMode::PropagateUnits,
        )
        .expect("validated configuration has a representable nonzero basis");
        let reorder = ReorderRing::new(config.decoding_window(), config.symbol_len());
        Self {
            config,
            cauchy,
            basis,
            latest_endpoint: None,
            next_delivery: Some(0),
            reorder,
        }
    }

    /// Validated coding configuration.
    pub const fn config(&self) -> &ValidatedConfig {
        &self.config
    }

    /// Greatest packet endpoint observed so far.
    pub const fn latest_endpoint(&self) -> Option<u64> {
        self.latest_endpoint
    }

    /// First source coordinate in the current decoding window.
    pub const fn window_start(&self) -> u64 {
        self.basis.first_source()
    }

    /// Current number of independent retained equations.
    pub const fn rank(&self) -> usize {
        self.basis.rank()
    }

    /// Next source awaiting an ordered decision, or `None` after `u64::MAX`.
    pub const fn next_delivery(&self) -> Option<u64> {
        self.next_delivery
    }

    /// Process an uncoded source packet.
    pub fn push_systematic(
        &mut self,
        packet: &SystematicPacket,
    ) -> Result<DecoderUpdate, DecoderError> {
        let mut events = Vec::new();
        let status = self.push_systematic_with_events(packet, &mut events)?;
        Ok(DecoderUpdate {
            innovation: status.innovation,
            rank: status.rank,
            events,
        })
    }

    /// Process an uncoded source packet using caller-owned event storage.
    ///
    /// `events` is cleared before processing so its allocation can be reused.
    pub fn push_systematic_with_events(
        &mut self,
        packet: &SystematicPacket,
        events: &mut Vec<DecoderEvent>,
    ) -> Result<DecoderStatus, DecoderError> {
        events.clear();
        self.push_systematic_with(packet, |event| events.push(event.into_owned()))
    }

    /// Process an uncoded source packet, delivering borrowed events to `on_event`
    /// without heap allocation.
    pub fn push_systematic_with(
        &mut self,
        packet: &SystematicPacket,
        on_event: impl FnMut(DecoderEventRef<'_>),
    ) -> Result<DecoderStatus, DecoderError> {
        self.push_parts_with(
            packet.context(),
            packet.source_sequence(),
            &[Gf256::ONE],
            packet.payload(),
            on_event,
        )
    }

    /// Process a raw uncoded source payload without packet wrapping or heap
    /// allocation.
    pub fn push_systematic_raw_with(
        &mut self,
        source_sequence: u64,
        payload: &[u8],
        on_event: impl FnMut(DecoderEventRef<'_>),
    ) -> Result<DecoderStatus, DecoderError> {
        self.push_parts_with(
            self.config.context(),
            source_sequence,
            &[Gf256::ONE],
            payload,
            on_event,
        )
    }

    /// Process a source-generated repair by regenerating its implicit vector.
    pub fn push_repair(
        &mut self,
        packet: &SourceRepairPacket,
    ) -> Result<DecoderUpdate, DecoderError> {
        let mut events = Vec::new();
        let status = self.push_repair_with_events(packet, &mut events)?;
        Ok(DecoderUpdate {
            innovation: status.innovation,
            rank: status.rank,
            events,
        })
    }

    /// Process a source-generated repair using caller-owned event storage.
    ///
    /// `events` is cleared before processing so its allocation can be reused.
    pub fn push_repair_with_events(
        &mut self,
        packet: &SourceRepairPacket,
        events: &mut Vec<DecoderEvent>,
    ) -> Result<DecoderStatus, DecoderError> {
        events.clear();
        self.push_repair_with(packet, |event| events.push(event.into_owned()))
    }

    /// Process a source-generated repair, delivering borrowed events to
    /// `on_event` without heap allocation.
    pub fn push_repair_with(
        &mut self,
        packet: &SourceRepairPacket,
        on_event: impl FnMut(DecoderEventRef<'_>),
    ) -> Result<DecoderStatus, DecoderError> {
        if packet.context() != self.config.context() {
            return Err(PacketError::ContextMismatch {
                expected: self.config.context(),
                actual: packet.context(),
            }
            .into());
        }
        self.push_repair_raw_with(packet.endpoint(), packet.payload(), on_event)
    }

    /// Process a raw source-generated repair payload without packet wrapping or
    /// heap allocation.
    pub fn push_repair_raw_with(
        &mut self,
        endpoint: u64,
        payload: &[u8],
        on_event: impl FnMut(DecoderEventRef<'_>),
    ) -> Result<DecoderStatus, DecoderError> {
        let mut coefficients = [Gf256::ZERO; MAX_DECODING_WINDOW];
        let (first_source, span) = fill_repair_coefficients(
            self.config.context(),
            &self.cauchy,
            endpoint,
            &mut coefficients,
        )?;
        self.push_parts_with(
            self.config.context(),
            first_source,
            &coefficients[..span],
            payload,
            on_event,
        )
    }

    /// Process either source-generated packet kind.
    pub fn push_source_packet(
        &mut self,
        packet: &SourcePacket,
    ) -> Result<DecoderUpdate, DecoderError> {
        let mut events = Vec::new();
        let status = self.push_source_packet_with_events(packet, &mut events)?;
        Ok(DecoderUpdate {
            innovation: status.innovation,
            rank: status.rank,
            events,
        })
    }

    /// Process either source-generated packet kind using caller-owned event storage.
    ///
    /// `events` is cleared before processing so its allocation can be reused.
    pub fn push_source_packet_with_events(
        &mut self,
        packet: &SourcePacket,
        events: &mut Vec<DecoderEvent>,
    ) -> Result<DecoderStatus, DecoderError> {
        events.clear();
        self.push_source_packet_with(packet, |event| events.push(event.into_owned()))
    }

    /// Process either source-generated packet kind, delivering borrowed events
    /// to `on_event` without heap allocation.
    pub fn push_source_packet_with(
        &mut self,
        packet: &SourcePacket,
        on_event: impl FnMut(DecoderEventRef<'_>),
    ) -> Result<DecoderStatus, DecoderError> {
        match packet {
            SourcePacket::Systematic(packet) => self.push_systematic_with(packet, on_event),
            SourcePacket::Repair(packet) => self.push_repair_with(packet, on_event),
        }
    }

    /// Process an intermediate-node packet with an explicit coding vector.
    pub fn push_recoded(&mut self, packet: &RecodedPacket) -> Result<DecoderUpdate, DecoderError> {
        let mut events = Vec::new();
        let status = self.push_recoded_with_events(packet, &mut events)?;
        Ok(DecoderUpdate {
            innovation: status.innovation,
            rank: status.rank,
            events,
        })
    }

    /// Process a recoded packet using caller-owned event storage.
    ///
    /// `events` is cleared before processing so its allocation can be reused.
    pub fn push_recoded_with_events(
        &mut self,
        packet: &RecodedPacket,
        events: &mut Vec<DecoderEvent>,
    ) -> Result<DecoderStatus, DecoderError> {
        self.push_equation_with_events(packet.equation(), events)
    }

    /// Process a recoded packet, delivering borrowed events to `on_event`
    /// without heap allocation.
    pub fn push_recoded_with(
        &mut self,
        packet: &RecodedPacket,
        on_event: impl FnMut(DecoderEventRef<'_>),
    ) -> Result<DecoderStatus, DecoderError> {
        self.push_equation_with(packet.equation(), on_event)
    }

    /// Process an explicit global coding equation, including a recoded packet.
    pub fn push_equation(
        &mut self,
        equation: &PacketEquation,
    ) -> Result<DecoderUpdate, DecoderError> {
        let mut events = Vec::new();
        let status = self.push_equation_with_events(equation, &mut events)?;
        Ok(DecoderUpdate {
            innovation: status.innovation,
            rank: status.rank,
            events,
        })
    }

    /// Process an explicit equation using caller-owned event storage.
    ///
    /// `events` is cleared before processing so its allocation can be reused.
    pub fn push_equation_with_events(
        &mut self,
        equation: &PacketEquation,
        events: &mut Vec<DecoderEvent>,
    ) -> Result<DecoderStatus, DecoderError> {
        events.clear();
        self.push_equation_with(equation, |event| events.push(event.into_owned()))
    }

    /// Process an explicit equation, delivering borrowed events to `on_event`
    /// without heap allocation.
    pub fn push_equation_with(
        &mut self,
        equation: &PacketEquation,
        on_event: impl FnMut(DecoderEventRef<'_>),
    ) -> Result<DecoderStatus, DecoderError> {
        self.push_parts_with(
            equation.context(),
            equation.first_source(),
            equation.coefficients(),
            equation.payload(),
            on_event,
        )
    }

    /// Process a raw explicit global coding equation without packet wrapping
    /// or heap allocation.
    pub fn push_equation_raw_with(
        &mut self,
        first_source: u64,
        coefficients: &[Gf256],
        payload: &[u8],
        on_event: impl FnMut(DecoderEventRef<'_>),
    ) -> Result<DecoderStatus, DecoderError> {
        validate_raw_equation(&self.config, first_source, coefficients, payload)?;
        self.push_parts_with(
            self.config.context(),
            first_source,
            coefficients,
            payload,
            on_event,
        )
    }

    fn push_parts_with(
        &mut self,
        context: CodingContext,
        first_source: u64,
        coefficients: &[Gf256],
        payload: &[u8],
        mut on_event: impl FnMut(DecoderEventRef<'_>),
    ) -> Result<DecoderStatus, DecoderError> {
        if context != self.config.context() {
            return Err(PacketError::ContextMismatch {
                expected: self.config.context(),
                actual: context,
            }
            .into());
        }
        let endpoint = first_source + (coefficients.len() as u64 - 1);
        let advances = self.latest_endpoint.is_none_or(|latest| endpoint > latest);
        let window_offset = self.config.decoding_window() as u64 - 1;
        let prospective_window_start = if advances {
            endpoint.saturating_sub(window_offset)
        } else {
            self.basis.first_source()
        };
        self.validate_parts(
            first_source,
            coefficients,
            payload,
            prospective_window_start,
        )?;

        if advances {
            if prospective_window_start > self.basis.first_source() {
                Self::settle_before(
                    &mut self.reorder,
                    &mut self.next_delivery,
                    prospective_window_start,
                    &mut on_event,
                );
                self.basis.advance_to(prospective_window_start)?;
                Self::deliver_ready(&mut self.reorder, &mut self.next_delivery, &mut on_event);
            }
            self.latest_endpoint = Some(endpoint);
        }

        let innovation = self
            .basis
            .insert_prevalidated(first_source, coefficients, payload);
        for (source_sequence, decoded_payload) in self.basis.newly_recovered() {
            let Some(next_delivery) = self.next_delivery else {
                break;
            };
            if source_sequence == next_delivery {
                on_event(DecoderEventRef::Decoded {
                    source_sequence,
                    payload: decoded_payload,
                });
                self.next_delivery = source_sequence.checked_add(1);
                Self::deliver_ready(&mut self.reorder, &mut self.next_delivery, &mut on_event);
            } else if source_sequence > next_delivery {
                self.reorder
                    .insert_if_absent(source_sequence, decoded_payload);
            }
        }
        Self::deliver_ready(&mut self.reorder, &mut self.next_delivery, &mut on_event);
        Ok(DecoderStatus {
            innovation,
            rank: self.basis.rank(),
        })
    }

    fn settle_before(
        reorder: &mut ReorderRing,
        next_delivery: &mut Option<u64>,
        limit: u64,
        on_event: &mut impl FnMut(DecoderEventRef<'_>),
    ) {
        while next_delivery.is_some_and(|sequence| sequence < limit) {
            let source_sequence = next_delivery.expect("checked as present above");
            if let Some(payload) = reorder.remove(source_sequence) {
                on_event(DecoderEventRef::Decoded {
                    source_sequence,
                    payload,
                });
                *next_delivery = source_sequence.checked_add(1);
            } else {
                let end_source = reorder
                    .next_present(source_sequence + 1, limit)
                    .unwrap_or(limit);
                if end_source == source_sequence + 1 {
                    on_event(DecoderEventRef::Lost { source_sequence });
                } else {
                    on_event(DecoderEventRef::LostRange {
                        first_source: source_sequence,
                        end_source,
                    });
                }
                *next_delivery = Some(end_source);
            }
        }
    }

    fn deliver_ready(
        reorder: &mut ReorderRing,
        next_delivery: &mut Option<u64>,
        on_event: &mut impl FnMut(DecoderEventRef<'_>),
    ) {
        while let Some(source_sequence) = *next_delivery {
            let Some(payload) = reorder.remove(source_sequence) else {
                break;
            };
            on_event(DecoderEventRef::Decoded {
                source_sequence,
                payload,
            });
            *next_delivery = source_sequence.checked_add(1);
        }
    }

    fn validate_parts(
        &self,
        first_source: u64,
        coefficients: &[Gf256],
        payload: &[u8],
        window_start: u64,
    ) -> Result<(), BasisError> {
        if payload.len() != self.config.symbol_len() {
            return Err(BasisError::WrongPayloadLength {
                expected: self.config.symbol_len(),
                actual: payload.len(),
            });
        }
        let window_last = window_start
            .checked_add(self.config.decoding_window() as u64 - 1)
            .ok_or(BasisError::WindowSequenceOverflow)?;
        for (offset, &coefficient) in coefficients.iter().enumerate() {
            if coefficient.is_zero() {
                continue;
            }
            let source_sequence = first_source + offset as u64;
            if source_sequence < window_start || source_sequence > window_last {
                return Err(BasisError::NonzeroOutsideWindow { source_sequence });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::Config;

    fn config() -> ValidatedConfig {
        Config {
            symbol_len: 4,
            ..Config::default()
        }
        .validate()
        .unwrap()
    }

    #[test]
    fn in_order_systematic_delivery_bypasses_reorder_ring() {
        let config = config();
        let mut decoder = IncrementalDecoder::new(config.clone());

        for source_sequence in 0..4 {
            let payload = vec![source_sequence as u8; config.symbol_len()];
            let packet = SystematicPacket::new(&config, source_sequence, payload.clone()).unwrap();
            assert_eq!(
                decoder.push_systematic(&packet).unwrap().events,
                vec![DecoderEvent::Decoded {
                    source_sequence,
                    payload,
                }]
            );
            assert!(decoder.reorder.is_empty());
        }
    }

    #[test]
    fn out_of_order_systematic_delivery_uses_reorder_ring() {
        let config = config();
        let mut decoder = IncrementalDecoder::new(config.clone());
        let first = SystematicPacket::new(&config, 0, vec![0; config.symbol_len()]).unwrap();
        let second = SystematicPacket::new(&config, 1, vec![1; config.symbol_len()]).unwrap();

        assert!(decoder.push_systematic(&second).unwrap().events.is_empty());
        assert!(decoder.reorder.contains(1));
        assert_eq!(
            decoder.push_systematic(&first).unwrap().events,
            vec![
                DecoderEvent::Decoded {
                    source_sequence: 0,
                    payload: vec![0; config.symbol_len()],
                },
                DecoderEvent::Decoded {
                    source_sequence: 1,
                    payload: vec![1; config.symbol_len()],
                },
            ]
        );
        assert!(decoder.reorder.is_empty());
    }
}
