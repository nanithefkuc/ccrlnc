//! Decoder-only forward-echelon basis with circular pivot slots.

#[cfg(test)]
use crate::PacketEquation;
use crate::basis::{Innovation, PayloadSlab, checked_window_last};
use crate::{BasisError, Gf256};

pub(crate) struct DecoderBasis {
    first_source: u64,
    width: usize,
    max_span: usize,
    symbol_len: usize,
    rank: usize,
    rows: Vec<Option<ForwardRow>>,
    payloads: PayloadSlab,
    newly_decoded: Vec<u64>,
    coefficient_scratch: Vec<Gf256>,
    payload_scratch: Vec<u8>,
    propagation_queue: Vec<u64>,
}

impl DecoderBasis {
    pub(crate) fn new(
        first_source: u64,
        width: usize,
        max_span: usize,
        symbol_len: usize,
    ) -> Result<Self, BasisError> {
        if width == 0 {
            return Err(BasisError::ZeroWidth);
        }
        if symbol_len == 0 {
            return Err(BasisError::ZeroSymbolLength);
        }
        debug_assert!(max_span != 0 && max_span <= width);
        checked_window_last(first_source, width)?;
        Ok(Self {
            first_source,
            width,
            max_span,
            symbol_len,
            rank: 0,
            rows: (0..width).map(|_| None).collect(),
            payloads: PayloadSlab::new(width, symbol_len),
            newly_decoded: Vec::with_capacity(width),
            coefficient_scratch: Vec::with_capacity(max_span),
            payload_scratch: Vec::with_capacity(symbol_len),
            propagation_queue: Vec::with_capacity(width),
        })
    }

    pub(crate) const fn first_source(&self) -> u64 {
        self.first_source
    }

    pub(crate) const fn rank(&self) -> usize {
        self.rank
    }

    pub(crate) fn advance_to(&mut self, new_first_source: u64) -> Result<(), BasisError> {
        if new_first_source < self.first_source {
            return Err(BasisError::WindowMovesBackward {
                current: self.first_source,
                requested: new_first_source,
            });
        }
        checked_window_last(new_first_source, self.width)?;
        let shift = new_first_source - self.first_source;
        if shift == 0 {
            return Ok(());
        }
        if shift >= self.width as u64 {
            self.rows.fill_with(|| None);
            self.rank = 0;
        } else {
            for offset in 0..shift as usize {
                let expired_source = self.first_source + offset as u64;
                let slot = self.slot_index(expired_source);
                if self.rows[slot]
                    .as_ref()
                    .is_some_and(|row| row.pivot_source == expired_source)
                {
                    self.rows[slot] = None;
                    self.rank -= 1;
                }
            }
        }
        self.first_source = new_first_source;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn insert(&mut self, equation: &PacketEquation) -> Result<Innovation, BasisError> {
        self.insert_parts(
            equation.first_source(),
            equation.coefficients(),
            equation.payload(),
        )
    }

    #[cfg(test)]
    pub(crate) fn insert_parts(
        &mut self,
        first_source: u64,
        input_coefficients: &[Gf256],
        input_payload: &[u8],
    ) -> Result<Innovation, BasisError> {
        self.validate_insert(first_source, input_coefficients, input_payload)?;
        Ok(self.insert_parts_prevalidated(first_source, input_coefficients, input_payload))
    }

    #[cfg(test)]
    fn validate_insert(
        &self,
        first_source: u64,
        input_coefficients: &[Gf256],
        input_payload: &[u8],
    ) -> Result<(), BasisError> {
        if input_payload.len() != self.symbol_len {
            return Err(BasisError::WrongPayloadLength {
                expected: self.symbol_len,
                actual: input_payload.len(),
            });
        }
        let window_last = checked_window_last(self.first_source, self.width)?;
        for (offset, &coefficient) in input_coefficients.iter().enumerate() {
            if coefficient == Gf256::ZERO {
                continue;
            }
            let source_sequence = first_source + offset as u64;
            if source_sequence < self.first_source || source_sequence > window_last {
                return Err(BasisError::NonzeroOutsideWindow { source_sequence });
            }
        }
        Ok(())
    }

    /// Reduce and insert an equation whose payload length and coefficient
    /// support the caller has already validated against the current window.
    pub(crate) fn insert_parts_prevalidated(
        &mut self,
        first_source: u64,
        input_coefficients: &[Gf256],
        input_payload: &[u8],
    ) -> Innovation {
        debug_assert_eq!(
            input_payload.len(),
            self.symbol_len,
            "insert_parts_prevalidated requires a caller-validated payload length"
        );
        if input_coefficients == [Gf256::ONE] && self.row(first_source).is_none() {
            let slot = self.slot_index(first_source);
            self.payloads.row_mut(slot).copy_from_slice(input_payload);
            self.rows[slot] = Some(ForwardRow {
                pivot_source: first_source,
                coefficients: vec![Gf256::ONE],
            });
            self.rank += 1;
            self.propagate_decoded(first_source);
            return Innovation::Innovative {
                pivot_source: first_source,
            };
        }

        let (mut coefficients, mut payload) = {
            let mut coefficients = core::mem::take(&mut self.coefficient_scratch);
            coefficients.clear();
            coefficients.extend_from_slice(input_coefficients);
            let mut payload = core::mem::take(&mut self.payload_scratch);
            payload.clear();
            payload.extend_from_slice(input_payload);
            (coefficients, payload)
        };
        let mut payload_coefficients = [Gf256::ZERO; crate::protocol::config::MAX_DECODING_WINDOW];
        let mut payload_sources = [&[][..]; crate::protocol::config::MAX_DECODING_WINDOW];
        let mut payload_source_count = 0;
        let scratch_first = first_source;
        let mut search_from = 0;

        let pivot_index = 'reduction: loop {
            let Some(index) = coefficients[search_from..]
                .iter()
                .position(|coefficient| *coefficient != Gf256::ZERO)
                .map(|index| search_from + index)
            else {
                fff::ops::mul_add_gather::<fff::Gf8>(
                    &mut payload,
                    &payload_coefficients[..payload_source_count],
                    &payload_sources[..payload_source_count],
                );
                if payload.iter().any(|value| *value != 0) {
                    self.coefficient_scratch = coefficients;
                    self.payload_scratch = payload;
                    return Innovation::Inconsistent;
                }
                break 'reduction None;
            };
            let pivot_source = scratch_first + index as u64;
            let Some(row) = self.row(pivot_source) else {
                break 'reduction Some(index);
            };
            let factor = coefficients[index];
            let required_len = index + row.coefficients.len();
            if coefficients.len() < required_len {
                coefficients.resize(required_len, Gf256::ZERO);
            }
            for (destination, &source) in coefficients[index..required_len]
                .iter_mut()
                .zip(&row.coefficients)
            {
                *destination += factor.mul(source);
            }
            let row_slot = self.slot_index(pivot_source);
            payload_coefficients[payload_source_count] = factor;
            payload_sources[payload_source_count] = self.payloads.row(row_slot);
            payload_source_count += 1;
            search_from = index + 1;
        };

        let Some(pivot_index) = pivot_index else {
            self.coefficient_scratch = coefficients;
            self.payload_scratch = payload;
            return Innovation::Dependent;
        };

        fff::ops::mul_add_gather::<fff::Gf8>(
            &mut payload,
            &payload_coefficients[..payload_source_count],
            &payload_sources[..payload_source_count],
        );

        coefficients.drain(..pivot_index);
        let pivot_source = scratch_first + pivot_index as u64;
        debug_assert_ne!(coefficients[0], Gf256::ZERO);
        let inverse = coefficients[0].inv();
        for coefficient in &mut coefficients {
            *coefficient *= inverse;
        }
        fff::ops::mul_assign::<fff::Gf8>(&mut payload, inverse);

        // Known later pivots are unit rows. Substitute them before committing
        // the new row so a newly solvable row starts propagation immediately.
        for (offset, coefficient) in coefficients.iter_mut().enumerate().skip(1) {
            let factor = *coefficient;
            if factor == Gf256::ZERO {
                continue;
            }
            let source = pivot_source + offset as u64;
            let Some(known_slot) = self
                .row(source)
                .filter(|row| row.is_unit())
                .map(|_| self.slot_index(source))
            else {
                continue;
            };
            *coefficient = Gf256::ZERO;
            fff::ops::mul_add::<fff::Gf8>(&mut payload, factor, self.payloads.row(known_slot));
        }
        trim_trailing_zeros(&mut coefficients);
        debug_assert!(coefficients.len() <= self.max_span);

        let is_unit = coefficients.len() == 1;
        let slot = self.slot_index(pivot_source);
        debug_assert!(self.rows[slot].is_none());
        self.payloads.row_mut(slot).copy_from_slice(&payload);
        let stored_coefficients = coefficients.clone();
        self.rows[slot] = Some(ForwardRow {
            pivot_source,
            coefficients: stored_coefficients,
        });
        self.rank += 1;
        if is_unit {
            self.propagate_decoded(pivot_source);
        }

        self.coefficient_scratch = coefficients;
        self.payload_scratch = payload;
        Innovation::Innovative { pivot_source }
    }

    pub(crate) fn drain_decoded(&mut self) -> Vec<(u64, Vec<u8>)> {
        let mut sources = core::mem::take(&mut self.newly_decoded);
        let mut decoded = Vec::with_capacity(sources.len());
        for &source in &sources {
            decoded.push({
                let payload = self
                    .row(source)
                    .map(|_| self.payloads.row(self.slot_index(source)).to_vec())
                    .expect("newly decoded rows remain retained until drained");
                (source, payload)
            });
        }
        sources.clear();
        self.newly_decoded = sources;
        decoded
    }

    fn propagate_decoded(&mut self, source: u64) {
        let mut queue = core::mem::take(&mut self.propagation_queue);
        queue.clear();
        queue.push(source);
        while let Some(known_source) = queue.pop() {
            self.newly_decoded.push(known_source);
            let known_slot = self
                .row(known_source)
                .map(|_| self.slot_index(known_source))
                .expect("a decoded pivot row is retained");
            let mut payload_coefficients =
                [Gf256::ZERO; crate::protocol::config::MAX_DECODING_WINDOW];
            let earliest_affected = known_source
                .saturating_sub((self.max_span - 1) as u64)
                .max(self.first_source);
            for pivot_source in earliest_affected..known_source {
                let Some(row) = self.row_mut(pivot_source) else {
                    continue;
                };
                let offset = (known_source - pivot_source) as usize;
                if offset >= row.coefficients.len() {
                    continue;
                }
                let factor = row.coefficients[offset];
                if factor == Gf256::ZERO {
                    continue;
                }
                row.coefficients[offset] = Gf256::ZERO;
                trim_trailing_zeros(&mut row.coefficients);
                let became_unit = row.is_unit();
                let row_slot = self.slot_index(pivot_source);
                payload_coefficients[row_slot] = factor;
                if became_unit {
                    queue.push(pivot_source);
                }
            }
            self.payloads
                .mul_add_rows_from_slot(known_slot, &payload_coefficients[..self.width]);
        }
        self.propagation_queue = queue;
    }

    fn slot_index(&self, source: u64) -> usize {
        (source % self.width as u64) as usize
    }

    fn row(&self, source: u64) -> Option<&ForwardRow> {
        self.rows[self.slot_index(source)]
            .as_ref()
            .filter(|row| row.pivot_source == source)
    }

    fn row_mut(&mut self, source: u64) -> Option<&mut ForwardRow> {
        let slot = self.slot_index(source);
        self.rows[slot]
            .as_mut()
            .filter(|row| row.pivot_source == source)
    }
}

struct ForwardRow {
    pivot_source: u64,
    coefficients: Vec<Gf256>,
}

impl ForwardRow {
    fn is_unit(&self) -> bool {
        self.coefficients.len() == 1
    }
}

fn trim_trailing_zeros(coefficients: &mut Vec<Gf256>) {
    while coefficients.last() == Some(&Gf256::ZERO) {
        coefficients.pop();
    }
    debug_assert!(!coefficients.is_empty());
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, ValidatedConfig};

    fn config() -> ValidatedConfig {
        Config {
            encoding_window: 4,
            decoding_window: 8,
            source_packets_per_repair: 2,
            recoding_window: 4,
            symbol_len: 4,
            sequence_bits: 8,
            max_reordering: 4,
        }
        .validate()
        .unwrap()
    }

    fn equation(
        config: &ValidatedConfig,
        first_source: u64,
        coefficients: &[u8],
        payload: Vec<u8>,
    ) -> PacketEquation {
        PacketEquation::new(
            config,
            first_source,
            coefficients.iter().copied().map(Gf256::from_raw).collect(),
            payload,
        )
        .unwrap()
    }

    #[test]
    fn progressively_resolves_a_noncontiguous_forward_chain() {
        let config = config();
        let source_zero = vec![10, 11, 12, 13];
        let source_two = vec![20, 21, 22, 23];
        let source_three = vec![30, 31, 32, 33];
        let xor = |left: &[u8], right: &[u8]| {
            left.iter()
                .zip(right)
                .map(|(left, right)| left ^ right)
                .collect()
        };
        let mut basis = DecoderBasis::new(0, 8, 4, 4).unwrap();

        basis
            .insert(&equation(
                &config,
                0,
                &[1, 0, 1],
                xor(&source_zero, &source_two),
            ))
            .unwrap();
        basis
            .insert(&equation(
                &config,
                2,
                &[1, 1],
                xor(&source_two, &source_three),
            ))
            .unwrap();
        assert!(basis.drain_decoded().is_empty());

        basis
            .insert(&PacketEquation::systematic(&config, 3, source_three.clone()).unwrap())
            .unwrap();
        let mut decoded = basis.drain_decoded();
        decoded.sort_by_key(|(source, _)| *source);
        assert_eq!(
            decoded,
            vec![(0, source_zero), (2, source_two), (3, source_three)]
        );
    }

    #[test]
    fn circular_slots_are_reused_without_stale_rows() {
        let config = config();
        let mut basis = DecoderBasis::new(0, 8, 4, 4).unwrap();

        for source in 0..32u64 {
            let window_start = source.saturating_sub(7);
            basis.advance_to(window_start).unwrap();
            let payload = vec![source as u8; 4];
            let systematic = PacketEquation::systematic(&config, source, payload.clone()).unwrap();
            assert!(matches!(
                basis.insert(&systematic),
                Ok(Innovation::Innovative { pivot_source }) if pivot_source == source
            ));
            assert_eq!(basis.drain_decoded(), vec![(source, payload)]);
            assert!(basis.rank() <= 8);
            assert_eq!(basis.row(source).unwrap().coefficients.len(), 1);
        }
    }

    #[test]
    fn compact_rows_never_exceed_the_negotiated_span() {
        let config = config();
        let mut basis = DecoderBasis::new(0, 8, 4, 4).unwrap();
        let payload = vec![1; 4];
        for first_source in 0..4 {
            basis
                .insert(&equation(
                    &config,
                    first_source,
                    &[1, 2, 3, 4],
                    payload.clone(),
                ))
                .unwrap();
        }
        assert!(
            basis
                .rows
                .iter()
                .flatten()
                .all(|row| row.coefficients.len() <= 4)
        );
    }

    #[test]
    fn advancement_expires_only_rows_before_the_new_window() {
        let config = config();
        let mut basis = DecoderBasis::new(0, 8, 4, 4).unwrap();
        let payload = vec![0; 4];

        for first_source in 0..3 {
            basis
                .insert(&equation(&config, first_source, &[1, 1], payload.clone()))
                .unwrap();
        }
        assert_eq!(basis.rank(), 3);

        basis.advance_to(1).unwrap();

        assert_eq!(basis.rank(), 2);
        assert!(basis.row(0).is_none());
        assert!(basis.row(1).is_some());
        assert!(basis.row(2).is_some());
        assert_eq!(
            basis.insert(&equation(&config, 1, &[1, 1], payload)),
            Ok(Innovation::Dependent)
        );
        assert_eq!(basis.rank(), 2);
    }

    #[test]
    fn sequential_advancement_expires_non_unit_rows_across_slot_reuse() {
        let config = config();
        let mut basis = DecoderBasis::new(0, 8, 4, 4).unwrap();

        for source in 0..32u64 {
            let window_start = source.saturating_sub(6);
            basis.advance_to(window_start).unwrap();
            basis
                .insert(&equation(&config, source, &[1, 1], vec![source as u8; 4]))
                .unwrap();
            assert_eq!(basis.rank(), (source + 1).min(7) as usize);
            assert!(basis.row(source).is_some());
            if source >= 7 {
                assert!(basis.row(source - 7).is_none());
            }
        }
    }
}
