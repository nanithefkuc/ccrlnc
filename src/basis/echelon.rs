//! Sliding-window wrapper around `gfm::incremental::Echelon<Gf8>`.

use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use fgf::{Elem, ops};
use gfm::incremental::{Echelon, EchelonMode, Innovation as GfmInnovation};

use crate::algebra::Gf8;
use crate::basis::{Innovation, checked_window_last};
use crate::protocol::MAX_DECODING_WINDOW;
use crate::{BasisError, Gf256};

/// Absolute-coordinate sliding window backed by `gfm::incremental::Echelon`.
pub(crate) struct SlidingEchelon {
    first_source: u64,
    width: usize,
    symbol_len: usize,
    inner: Echelon<Gf8>,
    coeffs_scratch: Vec<u8>,
}

impl fmt::Debug for SlidingEchelon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlidingEchelon")
            .field("first_source", &self.first_source)
            .field("width", &self.width)
            .field("symbol_len", &self.symbol_len)
            .field("rank", &self.inner.rank())
            .finish_non_exhaustive()
    }
}

impl SlidingEchelon {
    pub(crate) fn new(
        first_source: u64,
        width: usize,
        symbol_len: usize,
        mode: EchelonMode,
    ) -> Result<Self, BasisError> {
        debug_assert!(width != 0 && width <= MAX_DECODING_WINDOW);
        debug_assert!(symbol_len != 0);
        checked_window_last(first_source, width)?;
        let inner = Echelon::<Gf8>::new(width, symbol_len, mode)
            .expect("validated sliding-window geometry fits in Echelon");
        Ok(Self {
            first_source,
            width,
            symbol_len,
            inner,
            coeffs_scratch: vec![0u8; width],
        })
    }

    #[inline]
    pub(crate) const fn first_source(&self) -> u64 {
        self.first_source
    }

    #[inline]
    pub(crate) const fn rank(&self) -> usize {
        self.inner.rank()
    }

    /// Absolute pivot coordinates of retained rows in ascending order.
    pub(crate) fn pivots(&self) -> impl Iterator<Item = u64> + '_ {
        let base = self.first_source;
        self.inner
            .pivot_columns()
            .map(move |column| base + column as u64)
    }

    /// Advance the active window forward to `new_first_source`, returning how
    /// many retained rows were evicted.
    pub(crate) fn advance_to(&mut self, new_first_source: u64) -> Result<usize, BasisError> {
        debug_assert!(new_first_source >= self.first_source);
        checked_window_last(new_first_source, self.width)?;
        let shift = new_first_source - self.first_source;
        if shift == 0 {
            return Ok(0);
        }
        let previous_rank = self.inner.rank();
        // Clamp large jumps safely even on 32-bit targets.
        let count = usize::try_from(shift).unwrap_or(self.width).min(self.width);
        self.inner.advance_prefix(count);
        self.first_source = new_first_source;
        Ok(previous_rank - self.inner.rank())
    }

    /// Reduce and insert an equation whose payload length and coefficient
    /// support the caller has already validated against `[first_source, window_last]`.
    pub(crate) fn insert_prevalidated(
        &mut self,
        first_source: u64,
        coefficients: &[Gf256],
        payload: &[u8],
    ) -> Innovation {
        debug_assert_eq!(payload.len(), self.symbol_len);
        if coefficients.len() == 1 && coefficients[0].is_one() {
            debug_assert!(first_source >= self.first_source);
            let column = (first_source - self.first_source) as usize;
            let verdict = self.inner.absorb_unit(column, payload);
            return self.map_innovation(verdict);
        }

        self.coeffs_scratch.fill(0);
        if first_source >= self.first_source {
            let offset = (first_source - self.first_source) as usize;
            for (dst, &coeff) in self.coeffs_scratch[offset..].iter_mut().zip(coefficients) {
                *dst = coeff.to_raw();
            }
        } else {
            // Validation permits leading zeros below the window; they cannot
            // affect reduction and are skipped here.
            let skipped = (self.first_source - first_source) as usize;
            let src = if skipped < coefficients.len() {
                &coefficients[skipped..]
            } else {
                &[]
            };
            for (dst, &coeff) in self.coeffs_scratch.iter_mut().zip(src) {
                *dst = coeff.to_raw();
            }
        }
        let verdict = self.inner.absorb(&self.coeffs_scratch, payload);
        self.map_innovation(verdict)
    }

    /// Coordinates and borrowed payloads recovered by the most recent insertion.
    pub(crate) fn newly_recovered(&self) -> impl Iterator<Item = (u64, &[u8])> + '_ {
        let base = self.first_source;
        self.inner
            .newly_recovered()
            .map(move |(column, payload)| (base + column as u64, payload))
    }

    /// Linearly combine retained rows in ascending pivot order into caller
    /// buffers, returning the starting absolute source coordinate or `None`
    /// if the combination cancels to zero.
    pub(crate) fn combine_rows_into(
        &self,
        weights: &[Gf256],
        coeffs_out: &mut Vec<Gf256>,
        payload_out: &mut [u8],
    ) -> Option<u64> {
        debug_assert_eq!(weights.len(), self.inner.rank());
        debug_assert_eq!(payload_out.len(), self.symbol_len);

        let mut coeff_buf = [0u8; MAX_DECODING_WINDOW];
        let mut payload_coeffs = [Elem::<Gf8>::ZERO; MAX_DECODING_WINDOW];
        let mut payload_sources = [&[][..]; MAX_DECODING_WINDOW];
        let mut count = 0usize;

        for (row, &weight) in self.inner.retained_rows().zip(weights) {
            if weight.is_zero() {
                continue;
            }
            let inner_weight = weight.inner();
            row.mul_coefficients_add(&mut coeff_buf[..self.width], inner_weight);
            payload_coeffs[count] = inner_weight;
            payload_sources[count] = row.rhs();
            count += 1;
        }

        let live_coeffs = &coeff_buf[..self.width];
        let first = live_coeffs.iter().position(|&byte| byte != 0)?;
        let last = live_coeffs
            .iter()
            .rposition(|&byte| byte != 0)
            .expect("a first nonzero coefficient implies a last one");

        coeffs_out.clear();
        coeffs_out.extend(
            live_coeffs[first..=last]
                .iter()
                .copied()
                .map(Gf256::from_raw),
        );
        ops::mul_into_gather::<Gf8>(
            payload_out,
            &payload_coeffs[..count],
            &payload_sources[..count],
        );
        Some(self.first_source + first as u64)
    }

    #[inline]
    fn map_innovation(&self, innovation: GfmInnovation<usize>) -> Innovation {
        match innovation {
            GfmInnovation::Innovative { pivot } => Innovation::Innovative {
                pivot_source: self.first_source + pivot as u64,
            },
            GfmInnovation::Dependent => Innovation::Dependent,
            GfmInnovation::Inconsistent => Innovation::Inconsistent,
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::format;

    use super::*;

    #[test]
    fn debug_noop_advance_and_leading_zero_skip() {
        let mut echelon = SlidingEchelon::new(4, 4, 4, EchelonMode::Forward).unwrap();
        assert!(format!("{echelon:?}").contains("SlidingEchelon"));
        assert_eq!(echelon.advance_to(4), Ok(0));

        // Leading zero below window_start is skipped cleanly.
        let verdict = echelon.insert_prevalidated(3, &[Gf256::ZERO, Gf256::ONE], &[1, 2, 3, 4]);
        assert_eq!(verdict, Innovation::Innovative { pivot_source: 4 });
        assert_eq!(echelon.rank(), 1);
    }
}
