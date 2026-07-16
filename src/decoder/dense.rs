//! Dense scalar decoder used as the Phase 2 correctness oracle.

use crate::{DecodeError, Gf256, PacketEquation, ValidatedConfig};

/// Straightforward dense Gaussian-elimination decoder.
///
/// This implementation favors clarity over streaming behavior and performance.
/// It is the differential-test oracle for the incremental decoder introduced in
/// a later phase.
pub struct DenseDecoder;

impl DenseDecoder {
    /// Decode a contiguous interval from arbitrary finite-support equations.
    pub fn decode(
        config: &ValidatedConfig,
        first_source: u64,
        source_count: usize,
        equations: &[PacketEquation],
    ) -> Result<Vec<Vec<u8>>, DecodeError> {
        if source_count == 0 {
            return Err(DecodeError::ZeroSourceCount);
        }
        if source_count > config.decoding_window() {
            return Err(DecodeError::TooManySources {
                count: source_count,
                maximum: config.decoding_window(),
            });
        }
        let source_count_u64 =
            u64::try_from(source_count).map_err(|_| DecodeError::TargetSequenceOverflow)?;
        let target_end = first_source
            .checked_add(source_count_u64)
            .ok_or(DecodeError::TargetSequenceOverflow)?;

        let mut rows = Vec::with_capacity(equations.len());
        for equation in equations {
            if equation.context() != config.context() {
                return Err(DecodeError::ContextMismatch {
                    expected: config.context(),
                    actual: equation.context(),
                });
            }
            if equation.payload().len() != config.symbol_len() {
                return Err(DecodeError::WrongPayloadLength {
                    expected: config.symbol_len(),
                    actual: equation.payload().len(),
                });
            }
            let mut coefficients = vec![Gf256::ZERO; source_count];
            for (offset, &coefficient) in equation.coefficients().iter().enumerate() {
                if coefficient == Gf256::ZERO {
                    continue;
                }
                let source_sequence = equation.first_source() + offset as u64;
                if source_sequence < first_source || source_sequence >= target_end {
                    return Err(DecodeError::NonzeroOutsideTarget { source_sequence });
                }
                coefficients[(source_sequence - first_source) as usize] = coefficient;
            }
            rows.push(DenseRow {
                coefficients,
                payload: equation.payload().to_vec(),
            });
        }

        let mut rank = 0;
        for column in 0..source_count {
            let Some(pivot) =
                (rank..rows.len()).find(|&row| rows[row].coefficients[column] != Gf256::ZERO)
            else {
                continue;
            };
            rows.swap(rank, pivot);

            let inverse = rows[rank].coefficients[column]
                .inverse()
                .expect("a selected pivot is nonzero");
            scale_row(&mut rows[rank], inverse);

            let pivot_coefficients = rows[rank].coefficients.clone();
            let pivot_payload = rows[rank].payload.clone();
            for (row_index, row) in rows.iter_mut().enumerate() {
                if row_index == rank {
                    continue;
                }
                let factor = row.coefficients[column];
                if factor != Gf256::ZERO {
                    xor_scaled_row(row, factor, &pivot_coefficients, &pivot_payload);
                }
            }
            rank += 1;
        }

        for row in &rows[rank..] {
            if row.coefficients.iter().all(|value| *value == Gf256::ZERO)
                && row.payload.iter().any(|value| *value != 0)
            {
                return Err(DecodeError::InconsistentEquation);
            }
        }
        if rank != source_count {
            return Err(DecodeError::InsufficientRank {
                rank,
                required: source_count,
            });
        }

        Ok(rows
            .into_iter()
            .take(source_count)
            .map(|row| row.payload)
            .collect())
    }
}

struct DenseRow {
    coefficients: Vec<Gf256>,
    payload: Vec<u8>,
}

fn scale_row(row: &mut DenseRow, scale: Gf256) {
    for coefficient in &mut row.coefficients {
        *coefficient *= scale;
    }
    for value in &mut row.payload {
        *value = scale.mul(Gf256::from_byte(*value)).to_byte();
    }
}

fn xor_scaled_row(
    destination: &mut DenseRow,
    scale: Gf256,
    source_coefficients: &[Gf256],
    source_payload: &[u8],
) {
    for (destination, &source) in destination.coefficients.iter_mut().zip(source_coefficients) {
        *destination += scale.mul(source);
    }
    for (destination, &source) in destination.payload.iter_mut().zip(source_payload) {
        *destination ^= scale.mul(Gf256::from_byte(source)).to_byte();
    }
}
