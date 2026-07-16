//! Aligned incremental reduced-row-echelon basis.

use crate::{BasisError, Gf256, PacketEquation};

/// Result of inserting one equation into an RREF basis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BasisInsert {
    /// The coding vector added a new pivot and increased rank.
    Innovative {
        /// Absolute source coordinate of the new pivot.
        pivot_source: u64,
        /// Rank after insertion.
        rank: usize,
    },
    /// The equation reduced to an all-zero coding vector and payload.
    Dependent,
}

/// A scalar RREF basis aligned to a finite absolute source interval.
pub struct RrefBasis {
    first_source: u64,
    width: usize,
    symbol_len: usize,
    rows: Vec<BasisRow>,
}

impl RrefBasis {
    /// Construct an empty basis for `[first_source, first_source + width)`.
    pub fn new(first_source: u64, width: usize, symbol_len: usize) -> Result<Self, BasisError> {
        if width == 0 {
            return Err(BasisError::ZeroWidth);
        }
        if symbol_len == 0 {
            return Err(BasisError::ZeroSymbolLength);
        }
        checked_window_last(first_source, width)?;
        Ok(Self {
            first_source,
            width,
            symbol_len,
            rows: Vec::with_capacity(width),
        })
    }

    /// First absolute source coordinate represented by the basis.
    pub const fn first_source(&self) -> u64 {
        self.first_source
    }

    /// Number of represented source coordinates.
    pub const fn width(&self) -> usize {
        self.width
    }

    /// Number of independent equations currently retained.
    pub fn rank(&self) -> usize {
        self.rows.len()
    }

    /// Advance the represented interval and discard equations depending on
    /// expired coordinates.
    pub fn advance_to(&mut self, new_first_source: u64) -> Result<usize, BasisError> {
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
        let previous_rank = self.rows.len();
        if shift >= self.width as u64 {
            self.rows.clear();
            self.first_source = new_first_source;
            return Ok(previous_rank);
        }

        let shift = shift as usize;
        self.rows.retain(|row| {
            row.coefficients[..shift]
                .iter()
                .all(|value| *value == Gf256::ZERO)
        });
        for row in &mut self.rows {
            row.coefficients.copy_within(shift.., 0);
            row.coefficients[self.width - shift..].fill(Gf256::ZERO);
            row.pivot -= shift;
        }
        self.first_source = new_first_source;
        Ok(previous_rank - self.rows.len())
    }

    /// Reduce and insert one finite-support equation.
    pub fn insert(&mut self, equation: &PacketEquation) -> Result<BasisInsert, BasisError> {
        self.insert_parts(
            equation.first_source(),
            equation.coefficients(),
            equation.payload(),
        )
    }

    pub(crate) fn insert_parts(
        &mut self,
        first_source: u64,
        input_coefficients: &[Gf256],
        input_payload: &[u8],
    ) -> Result<BasisInsert, BasisError> {
        if input_payload.len() != self.symbol_len {
            return Err(BasisError::WrongPayloadLength {
                expected: self.symbol_len,
                actual: input_payload.len(),
            });
        }
        let window_last = checked_window_last(self.first_source, self.width)?;
        let mut coefficients = vec![Gf256::ZERO; self.width];
        for (offset, &coefficient) in input_coefficients.iter().enumerate() {
            if coefficient == Gf256::ZERO {
                continue;
            }
            let source_sequence = first_source + offset as u64;
            if source_sequence < self.first_source || source_sequence > window_last {
                return Err(BasisError::NonzeroOutsideWindow { source_sequence });
            }
            coefficients[(source_sequence - self.first_source) as usize] = coefficient;
        }
        let mut payload = input_payload.to_vec();

        for row in &self.rows {
            let factor = coefficients[row.pivot];
            if factor != Gf256::ZERO {
                xor_scaled(
                    &mut coefficients,
                    &mut payload,
                    factor,
                    &row.coefficients,
                    &row.payload,
                );
            }
        }

        let Some(pivot) = coefficients.iter().position(|value| *value != Gf256::ZERO) else {
            if payload.iter().any(|value| *value != 0) {
                return Err(BasisError::InconsistentEquation);
            }
            return Ok(BasisInsert::Dependent);
        };

        let inverse = coefficients[pivot]
            .inverse()
            .expect("a selected pivot is nonzero");
        scale(&mut coefficients, &mut payload, inverse);

        for row in &mut self.rows {
            let factor = row.coefficients[pivot];
            if factor != Gf256::ZERO {
                xor_scaled(
                    &mut row.coefficients,
                    &mut row.payload,
                    factor,
                    &coefficients,
                    &payload,
                );
            }
        }

        let position = self
            .rows
            .binary_search_by_key(&pivot, |row| row.pivot)
            .expect_err("the new pivot is absent from an RREF basis");
        self.rows.insert(
            position,
            BasisRow {
                pivot,
                coefficients,
                payload,
            },
        );
        Ok(BasisInsert::Innovative {
            pivot_source: self.first_source + pivot as u64,
            rank: self.rows.len(),
        })
    }

    /// Iterate over source symbols represented by unit rows.
    pub fn decoded_symbols(&self) -> impl Iterator<Item = (u64, &[u8])> {
        self.rows.iter().filter_map(move |row| {
            let unit = row.coefficients.iter().enumerate().all(|(column, value)| {
                if column == row.pivot {
                    *value == Gf256::ONE
                } else {
                    *value == Gf256::ZERO
                }
            });
            unit.then_some((self.first_source + row.pivot as u64, row.payload.as_slice()))
        })
    }

    pub(crate) fn combine_rows(&self, weights: &[Gf256]) -> Option<(u64, Vec<Gf256>, Vec<u8>)> {
        debug_assert_eq!(weights.len(), self.rows.len());
        let mut coefficients = vec![Gf256::ZERO; self.width];
        let mut payload = vec![0; self.symbol_len];
        for (row, &weight) in self.rows.iter().zip(weights) {
            if weight != Gf256::ZERO {
                xor_scaled(
                    &mut coefficients,
                    &mut payload,
                    weight,
                    &row.coefficients,
                    &row.payload,
                );
            }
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
        Some((self.first_source + first as u64, coefficients, payload))
    }
}

struct BasisRow {
    pivot: usize,
    coefficients: Vec<Gf256>,
    payload: Vec<u8>,
}

fn checked_window_last(first_source: u64, width: usize) -> Result<u64, BasisError> {
    let width_minus_one =
        u64::try_from(width - 1).map_err(|_| BasisError::WindowSequenceOverflow)?;
    first_source
        .checked_add(width_minus_one)
        .ok_or(BasisError::WindowSequenceOverflow)
}

fn scale(coefficients: &mut [Gf256], payload: &mut [u8], factor: Gf256) {
    for coefficient in coefficients {
        *coefficient *= factor;
    }
    crate::kernel::scale(payload, factor);
}

fn xor_scaled(
    destination_coefficients: &mut [Gf256],
    destination_payload: &mut [u8],
    factor: Gf256,
    source_coefficients: &[Gf256],
    source_payload: &[u8],
) {
    assert_eq!(destination_coefficients.len(), source_coefficients.len());
    assert_eq!(destination_payload.len(), source_payload.len());
    for (destination, &source) in destination_coefficients.iter_mut().zip(source_coefficients) {
        *destination += factor.mul(source);
    }
    crate::kernel::xor_scaled(destination_payload, factor, source_payload);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basis_rejects_invalid_windows_and_input_without_mutating_state() {
        assert!(matches!(
            RrefBasis::new(0, 0, 1),
            Err(BasisError::ZeroWidth)
        ));
        assert!(matches!(
            RrefBasis::new(0, 1, 0),
            Err(BasisError::ZeroSymbolLength)
        ));
        assert!(matches!(
            RrefBasis::new(u64::MAX, 2, 1),
            Err(BasisError::WindowSequenceOverflow)
        ));

        let mut basis = RrefBasis::new(5, 2, 2).unwrap();
        assert_eq!(basis.advance_to(5), Ok(0));
        assert_eq!(
            basis.advance_to(4),
            Err(BasisError::WindowMovesBackward {
                current: 5,
                requested: 4,
            })
        );
        assert_eq!(
            basis.insert_parts(5, &[Gf256::ONE], &[0]),
            Err(BasisError::WrongPayloadLength {
                expected: 2,
                actual: 1,
            })
        );
        assert_eq!(
            basis.insert_parts(4, &[Gf256::ONE], &[0; 2]),
            Err(BasisError::NonzeroOutsideWindow { source_sequence: 4 })
        );
        assert_eq!(basis.rank(), 0);

        basis.insert_parts(5, &[Gf256::ONE], &[1; 2]).unwrap();
        assert_eq!(basis.advance_to(7), Ok(1));
        assert_eq!(basis.first_source(), 7);
        assert_eq!(basis.rank(), 0);
    }
}
