//! Dense decoder backed by `gfm::dense::Ple`.

use alloc::vec::Vec;

use gfm::dense::{Matrix, Ple, SolveScratch};

use crate::algebra::Gf8;
use crate::{DecodeError, PacketEquation, ValidatedConfig};

/// Batch dense Gaussian-elimination decoder.
///
/// Useful as a reference oracle for differential testing against
/// [`IncrementalDecoder`](crate::IncrementalDecoder).
#[derive(Clone, Copy, Debug, Default)]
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

        let row_count = equations.len();
        let symbol_len = config.symbol_len();
        let mut matrix = if row_count == 0 {
            None
        } else {
            Some(
                Matrix::<Gf8>::zeros(row_count, source_count)
                    .expect("validated dense decoder matrix geometry fits in usize"),
            )
        };
        let mut rhs = if row_count == 0 {
            None
        } else {
            Some(
                Matrix::<Gf8>::zeros(row_count, symbol_len)
                    .expect("validated dense decoder RHS geometry fits in usize"),
            )
        };

        for (row_index, equation) in equations.iter().enumerate() {
            if equation.context() != config.context() {
                return Err(DecodeError::ContextMismatch {
                    expected: config.context(),
                    actual: equation.context(),
                });
            }
            if equation.payload().len() != symbol_len {
                return Err(DecodeError::WrongPayloadLength {
                    expected: symbol_len,
                    actual: equation.payload().len(),
                });
            }
            let a = matrix
                .as_mut()
                .expect("non-empty equations allocate matrix");
            let b = rhs.as_mut().expect("non-empty equations allocate RHS");
            for (offset, &coefficient) in equation.coefficients().iter().enumerate() {
                if coefficient.is_zero() {
                    continue;
                }
                let source_sequence = equation.first_source() + offset as u64;
                if source_sequence < first_source || source_sequence >= target_end {
                    return Err(DecodeError::NonzeroOutsideTarget { source_sequence });
                }
                a.set(
                    row_index,
                    (source_sequence - first_source) as usize,
                    coefficient.inner(),
                );
            }
            b.row_mut(row_index).copy_from_slice(equation.payload());
        }

        let (Some(a), Some(b)) = (matrix, rhs) else {
            return Err(DecodeError::InsufficientRank {
                rank: 0,
                required: source_count,
            });
        };

        let ple = Ple::decompose(a);
        let mut solution = Matrix::<Gf8>::zeros(source_count, symbol_len)
            .expect("validated dense decoder solution geometry fits in usize");
        let mut scratch = SolveScratch::new();
        // Preserve error precedence: report inconsistency even when rank-deficient.
        if ple.solve_into(&b, &mut solution, &mut scratch).is_err() {
            return Err(DecodeError::InconsistentEquation);
        }
        if ple.rank() != source_count {
            return Err(DecodeError::InsufficientRank {
                rank: ple.rank(),
                required: source_count,
            });
        }
        Ok((0..source_count)
            .map(|row| solution.row(row).to_vec())
            .collect())
    }
}
