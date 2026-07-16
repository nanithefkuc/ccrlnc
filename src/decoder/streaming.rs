//! Incremental shifted-window CCRLNC decoder.

use std::collections::BTreeMap;

use crate::{
    BasisError, BasisInsert, CauchyAllocator, CodingContext, DecoderError, Gf256, PacketEquation,
    RecodedPacket, SourcePacket, SourceRepairPacket, SystematicPacket, ValidatedConfig,
};

use super::basis::DecoderBasis;
use super::{DecoderEvent, DecoderInnovation, DecoderStatus, DecoderUpdate};

/// Streaming decoder backed by an aligned incremental RREF basis.
pub struct IncrementalDecoder {
    config: ValidatedConfig,
    cauchy: CauchyAllocator,
    basis: DecoderBasis,
    latest_endpoint: Option<u64>,
    next_delivery: Option<u64>,
    decoded: BTreeMap<u64, Vec<u8>>,
}

impl IncrementalDecoder {
    /// Construct an empty decoder whose source stream begins at sequence zero.
    pub fn new(config: ValidatedConfig) -> Self {
        let cauchy = CauchyAllocator::new(&config);
        let basis = DecoderBasis::new(
            0,
            config.decoding_window(),
            config.recoding_window(),
            config.symbol_len(),
        )
        .expect("validated configuration has a representable nonzero basis");
        Self {
            config,
            cauchy,
            basis,
            latest_endpoint: None,
            next_delivery: Some(0),
            decoded: BTreeMap::new(),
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
    pub fn rank(&self) -> usize {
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
        self.push_parts_with_events(
            packet.context(),
            packet.source_sequence(),
            &[Gf256::ONE],
            packet.payload(),
            events,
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
        let coefficients = packet.coefficients(&self.config, &self.cauchy)?;
        self.push_parts_with_events(
            packet.context(),
            packet.first_source(),
            &coefficients,
            packet.payload(),
            events,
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
        match packet {
            SourcePacket::Systematic(packet) => self.push_systematic_with_events(packet, events),
            SourcePacket::Repair(packet) => self.push_repair_with_events(packet, events),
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
        self.push_parts_with_events(
            equation.context(),
            equation.first_source(),
            equation.coefficients(),
            equation.payload(),
            events,
        )
    }

    fn push_parts_with_events(
        &mut self,
        context: CodingContext,
        first_source: u64,
        coefficients: &[Gf256],
        payload: &[u8],
        events: &mut Vec<DecoderEvent>,
    ) -> Result<DecoderStatus, DecoderError> {
        if context != self.config.context() {
            return Err(crate::PacketError::ContextMismatch {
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
            let new_window_start = prospective_window_start;
            if new_window_start > self.basis.first_source() {
                self.cache_decoded_symbols(events);
                self.settle_before(new_window_start, events);
                self.basis.advance_to(new_window_start)?;
                self.deliver_ready(events);
            }
            self.latest_endpoint = Some(endpoint);
        }

        let innovation = match self.basis.insert_parts(first_source, coefficients, payload) {
            Ok(BasisInsert::Innovative { pivot_source, .. }) => {
                DecoderInnovation::Innovative { pivot_source }
            }
            Ok(BasisInsert::Dependent) => DecoderInnovation::Dependent,
            Err(BasisError::InconsistentEquation) => DecoderInnovation::Inconsistent,
            Err(error) => return Err(error.into()),
        };
        self.cache_decoded_symbols(events);
        self.deliver_ready(events);
        Ok(DecoderStatus {
            innovation,
            rank: self.basis.rank(),
        })
    }

    fn cache_decoded_symbols(&mut self, events: &mut Vec<DecoderEvent>) {
        for (source_sequence, payload) in self.basis.drain_decoded() {
            let Some(next_delivery) = self.next_delivery else {
                return;
            };
            if source_sequence == next_delivery {
                events.push(DecoderEvent::Decoded {
                    source_sequence,
                    payload,
                });
                self.next_delivery = source_sequence.checked_add(1);
                self.deliver_ready(events);
            } else if source_sequence > next_delivery {
                self.decoded.entry(source_sequence).or_insert(payload);
            }
        }
    }

    fn settle_before(&mut self, limit: u64, events: &mut Vec<DecoderEvent>) {
        while self.next_delivery.is_some_and(|sequence| sequence < limit) {
            let source_sequence = self.next_delivery.expect("checked as present above");
            if let Some(payload) = self.decoded.remove(&source_sequence) {
                events.push(DecoderEvent::Decoded {
                    source_sequence,
                    payload,
                });
            } else {
                let end_source = self
                    .decoded
                    .range((source_sequence + 1)..limit)
                    .next()
                    .map_or(limit, |(&sequence, _)| sequence);
                if end_source == source_sequence + 1 {
                    events.push(DecoderEvent::Lost { source_sequence });
                } else {
                    events.push(DecoderEvent::LostRange {
                        first_source: source_sequence,
                        end_source,
                    });
                }
                self.next_delivery = Some(end_source);
                continue;
            }
            self.next_delivery = source_sequence.checked_add(1);
        }
    }

    fn deliver_ready(&mut self, events: &mut Vec<DecoderEvent>) {
        while let Some(source_sequence) = self.next_delivery {
            let Some(payload) = self.decoded.remove(&source_sequence) else {
                break;
            };
            events.push(DecoderEvent::Decoded {
                source_sequence,
                payload,
            });
            self.next_delivery = source_sequence.checked_add(1);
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
            if coefficient == Gf256::ZERO {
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
    fn in_order_systematic_delivery_bypasses_reorder_map() {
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
            assert!(decoder.decoded.is_empty());
        }
    }

    #[test]
    fn out_of_order_systematic_delivery_uses_reorder_map() {
        let config = config();
        let mut decoder = IncrementalDecoder::new(config.clone());
        let first = SystematicPacket::new(&config, 0, vec![0; config.symbol_len()]).unwrap();
        let second = SystematicPacket::new(&config, 1, vec![1; config.symbol_len()]).unwrap();

        assert!(decoder.push_systematic(&second).unwrap().events.is_empty());
        assert_eq!(decoder.decoded.keys().copied().collect::<Vec<_>>(), vec![1]);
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
        assert!(decoder.decoded.is_empty());
    }
}
