//! Recoder-private forward-echelon basis with circular pivot slots.

use crate::basis::{Innovation, PayloadSlab, checked_window_last};
use crate::protocol::config::MAX_DECODING_WINDOW;
use crate::{BasisError, Gf256};

/// A retained innovative equation stored relative to its own pivot.
///
/// A forward-echelon row is zero at every coordinate below its pivot, so
/// `coefficients[0]` is the normalized pivot value and index `offset` denotes
/// absolute coordinate `pivot_source + offset`. Trailing zeros are trimmed.
struct EchelonRow {
    pivot_source: u64,
    coefficients: Vec<Gf256>,
}

/// An intermediate-node basis constrained to a `width`-wide source interval.
///
/// Rows are kept in forward echelon rather than reduced row echelon: a recoder
/// only needs the retained span, so the back-substitution pass that reduced row
/// echelon form would require on every insertion is pure overhead here.
pub(super) struct RecoderBasis {
    first_source: u64,
    width: usize,
    symbol_len: usize,
    rank: usize,
    rows: Vec<Option<EchelonRow>>,
    payloads: PayloadSlab,
    recycled: Vec<Vec<Gf256>>,
    scratch_coefficients: Vec<Gf256>,
    scratch_payload: Vec<u8>,
}

impl RecoderBasis {
    pub(super) fn new(
        first_source: u64,
        width: usize,
        symbol_len: usize,
    ) -> Result<Self, BasisError> {
        if width == 0 {
            return Err(BasisError::ZeroWidth);
        }
        if symbol_len == 0 {
            return Err(BasisError::ZeroSymbolLength);
        }
        debug_assert!(width <= MAX_DECODING_WINDOW);
        checked_window_last(first_source, width)?;
        Ok(Self {
            first_source,
            width,
            symbol_len,
            rank: 0,
            rows: (0..width).map(|_| None).collect(),
            payloads: PayloadSlab::new(width, symbol_len),
            recycled: Vec::with_capacity(width),
            scratch_coefficients: vec![Gf256::ZERO; width],
            scratch_payload: vec![0; symbol_len],
        })
    }

    pub(super) const fn first_source(&self) -> u64 {
        self.first_source
    }

    pub(super) const fn rank(&self) -> usize {
        self.rank
    }

    /// Absolute pivot coordinates of the retained rows, in ascending order.
    ///
    /// This is the order in which [`RecoderBasis::combine_rows`] consumes
    /// mixing weights.
    pub(super) fn pivots(&self) -> impl Iterator<Item = u64> + '_ {
        self.columns()
            .filter_map(|(_, pivot_source, row)| row.is_some().then_some(pivot_source))
    }

    /// Advance the represented interval, discarding rows pivoted on expired
    /// coordinates.
    ///
    /// Rows are zero below their own pivot, so a surviving row never references
    /// an expired coordinate and never needs rewriting.
    pub(super) fn advance_to(&mut self, new_first_source: u64) -> Result<usize, BasisError> {
        if new_first_source < self.first_source {
            return Err(BasisError::WindowMovesBackward {
                current: self.first_source,
                requested: new_first_source,
            });
        }
        checked_window_last(new_first_source, self.width)?;
        let shift = new_first_source - self.first_source;
        if shift == 0 {
            return Ok(0);
        }
        let evicted = if shift >= self.width as u64 {
            let evicted = self.rank;
            for slot in 0..self.width {
                self.release(slot);
            }
            evicted
        } else {
            let previous_rank = self.rank;
            for offset in 0..shift {
                let expired = self.first_source + offset;
                let slot = self.slot_index(expired);
                if self.rows[slot]
                    .as_ref()
                    .is_some_and(|row| row.pivot_source == expired)
                {
                    self.release(slot);
                }
            }
            previous_rank - self.rank
        };
        self.first_source = new_first_source;
        Ok(evicted)
    }

    /// Reduce and insert one equation whose payload length and coefficient
    /// support the caller has already validated against the current window.
    pub(super) fn insert_prevalidated(
        &mut self,
        first_source: u64,
        input_coefficients: &[Gf256],
        input_payload: &[u8],
    ) -> Innovation {
        debug_assert_eq!(input_payload.len(), self.symbol_len);

        if input_coefficients == [Gf256::ONE] && self.row(first_source).is_none() {
            let slot = self.slot_index(first_source);
            self.payloads.row_mut(slot).copy_from_slice(input_payload);
            let mut unit = self.row_buffer();
            unit.push(Gf256::ONE);
            self.occupy(slot, first_source, unit);
            return Innovation::Innovative {
                pivot_source: first_source,
            };
        }

        let mut coefficients = core::mem::take(&mut self.scratch_coefficients);
        self.load_coefficients(&mut coefficients, first_source, input_coefficients);
        let mut payload = core::mem::take(&mut self.scratch_payload);
        payload.copy_from_slice(input_payload);

        let mut payload_coefficients = [Gf256::ZERO; MAX_DECODING_WINDOW];
        let mut payload_sources = [&[][..]; MAX_DECODING_WINDOW];
        let mut payload_source_count = 0;
        let mut search_from = 0;

        let pivot_index = loop {
            let Some(index) = coefficients[search_from..]
                .iter()
                .position(|coefficient| *coefficient != Gf256::ZERO)
                .map(|index| search_from + index)
            else {
                break None;
            };
            let pivot_source = self.first_source + index as u64;
            let Some(row) = self.row(pivot_source) else {
                break Some(index);
            };
            let factor = coefficients[index];
            let end = index + row.coefficients.len();
            for (destination, &source) in coefficients[index..end].iter_mut().zip(&row.coefficients)
            {
                *destination += factor.mul(source);
            }
            payload_coefficients[payload_source_count] = factor;
            payload_sources[payload_source_count] =
                self.payloads.row(self.slot_index(pivot_source));
            payload_source_count += 1;
            search_from = index + 1;
        };

        fff::ops::mul_add_gather::<fff::Gf8>(
            &mut payload,
            &payload_coefficients[..payload_source_count],
            &payload_sources[..payload_source_count],
        );

        let innovation = match pivot_index {
            None if payload.iter().any(|value| *value != 0) => Innovation::Inconsistent,
            None => Innovation::Dependent,
            Some(pivot_index) => {
                let pivot_source = self.first_source + pivot_index as u64;
                debug_assert_ne!(coefficients[pivot_index], Gf256::ZERO);
                let inverse = coefficients[pivot_index].inv();
                let mut stored = self.row_buffer();
                if inverse == Gf256::ONE {
                    stored.extend_from_slice(&coefficients[pivot_index..]);
                } else {
                    stored.extend(
                        coefficients[pivot_index..]
                            .iter()
                            .map(|coefficient| coefficient.mul(inverse)),
                    );
                    fff::ops::mul_assign::<fff::Gf8>(&mut payload, inverse);
                }
                while stored.last() == Some(&Gf256::ZERO) {
                    stored.pop();
                }
                let slot = self.slot_index(pivot_source);
                self.payloads.row_mut(slot).copy_from_slice(&payload);
                self.occupy(slot, pivot_source, stored);
                Innovation::Innovative { pivot_source }
            }
        };

        // Zeroing costs one pass over `width` bytes and keeps the next load a
        // bounded copy rather than a full clear plus copy.
        coefficients.fill(Gf256::ZERO);
        self.scratch_coefficients = coefficients;
        self.scratch_payload = payload;
        innovation
    }

    /// Mix the retained rows with one weight each, in ascending pivot order.
    ///
    /// Returns `None` when the weighted combination cancels to the zero vector.
    pub(super) fn combine_rows(&self, weights: &[Gf256]) -> Option<(u64, Vec<Gf256>, Vec<u8>)> {
        debug_assert_eq!(weights.len(), self.rank);
        let mut coefficients = vec![Gf256::ZERO; self.width];
        let mut payload_coefficients = [Gf256::ZERO; MAX_DECODING_WINDOW];
        let mut payload_sources = [&[][..]; MAX_DECODING_WINDOW];
        let mut payload_source_count = 0;
        let mut weights = weights.iter();
        for (column, pivot_source, row) in self.columns() {
            let Some(row) = row else { continue };
            let weight = *weights.next().expect("one weight per retained row");
            if weight == Gf256::ZERO {
                continue;
            }
            let end = column + row.coefficients.len();
            for (destination, &source) in
                coefficients[column..end].iter_mut().zip(&row.coefficients)
            {
                *destination += weight.mul(source);
            }
            payload_coefficients[payload_source_count] = weight;
            payload_sources[payload_source_count] =
                self.payloads.row(self.slot_index(pivot_source));
            payload_source_count += 1;
        }

        let first = coefficients
            .iter()
            .position(|coefficient| *coefficient != Gf256::ZERO)?;
        let last = coefficients
            .iter()
            .rposition(|coefficient| *coefficient != Gf256::ZERO)
            .expect("a first nonzero coefficient implies a last one");
        coefficients.truncate(last + 1);
        coefficients.drain(..first);

        let mut payload = vec![0; self.symbol_len];
        fff::ops::mul_add_gather::<fff::Gf8>(
            &mut payload,
            &payload_coefficients[..payload_source_count],
            &payload_sources[..payload_source_count],
        );
        Some((self.first_source + first as u64, coefficients, payload))
    }

    /// Copy an input coding vector into the window-aligned zeroed scratch row.
    fn load_coefficients(&self, scratch: &mut [Gf256], first_source: u64, input: &[Gf256]) {
        debug_assert!(
            scratch
                .iter()
                .all(|coefficient| *coefficient == Gf256::ZERO)
        );
        if first_source >= self.first_source {
            let offset = (first_source - self.first_source) as usize;
            scratch[offset..offset + input.len()].copy_from_slice(input);
        } else {
            // Validation permits leading zeros below the window; they cannot
            // contribute to the reduction and are dropped here.
            let skipped = (self.first_source - first_source) as usize;
            let retained = input.len().saturating_sub(skipped);
            scratch[..retained].copy_from_slice(&input[input.len() - retained..]);
        }
    }

    /// Every window column paired with its absolute coordinate and row.
    fn columns(&self) -> impl Iterator<Item = (usize, u64, Option<&EchelonRow>)> + '_ {
        (0..self.width).map(move |column| {
            let pivot_source = self.first_source + column as u64;
            let row = self.rows[self.slot_index(pivot_source)]
                .as_ref()
                .filter(|row| row.pivot_source == pivot_source);
            (column, pivot_source, row)
        })
    }

    /// A cleared coefficient buffer, recycled from an evicted row when one is
    /// available.
    fn row_buffer(&mut self) -> Vec<Gf256> {
        let width = self.width;
        let mut buffer = self
            .recycled
            .pop()
            .unwrap_or_else(|| Vec::with_capacity(width));
        buffer.clear();
        buffer
    }

    fn occupy(&mut self, slot: usize, pivot_source: u64, coefficients: Vec<Gf256>) {
        debug_assert!(self.rows[slot].is_none());
        self.rows[slot] = Some(EchelonRow {
            pivot_source,
            coefficients,
        });
        self.rank += 1;
    }

    fn release(&mut self, slot: usize) {
        if let Some(row) = self.rows[slot].take() {
            self.recycled.push(row.coefficients);
            self.rank -= 1;
        }
    }

    fn slot_index(&self, source: u64) -> usize {
        (source % self.width as u64) as usize
    }

    fn row(&self, source: u64) -> Option<&EchelonRow> {
        self.rows[self.slot_index(source)]
            .as_ref()
            .filter(|row| row.pivot_source == source)
    }
}
