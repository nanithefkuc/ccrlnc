//! Absolute window-interval arithmetic shared by basis implementations.

use crate::BasisError;

/// Last absolute coordinate of the `width`-wide interval at `first_source`.
pub(crate) fn checked_window_last(first_source: u64, width: usize) -> Result<u64, BasisError> {
    let width_minus_one =
        u64::try_from(width - 1).map_err(|_| BasisError::WindowSequenceOverflow)?;
    first_source
        .checked_add(width_minus_one)
        .ok_or(BasisError::WindowSequenceOverflow)
}
