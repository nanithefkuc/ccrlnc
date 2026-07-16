//! Wrapped wire sequence-number validation and unwrapping.

use crate::{SequenceError, ValidatedConfig};

/// Maps wrapped wire values to the nearest admissible absolute sequence.
#[derive(Clone, Debug)]
pub struct SequenceUnwrapper {
    bits: u8,
    modulus: i128,
    maximum_reordering: u64,
    latest: Option<u64>,
}

impl SequenceUnwrapper {
    /// Construct an empty sequence context from validated configuration.
    pub fn new(config: &ValidatedConfig) -> Self {
        Self {
            bits: config.sequence_bits(),
            modulus: 1i128 << config.sequence_bits(),
            maximum_reordering: config.max_reordering() as u64,
            latest: None,
        }
    }

    /// Greatest absolute sequence number accepted so far.
    pub const fn latest(&self) -> Option<u64> {
        self.latest
    }

    /// Unwrap and record one wire sequence number.
    pub fn unwrap(&mut self, wire: u64) -> Result<u64, SequenceError> {
        if self.bits < 64 && wire >= (1u64 << self.bits) {
            return Err(SequenceError::WireValueOutOfRange {
                value: wire,
                bits: self.bits,
            });
        }

        let Some(latest) = self.latest else {
            self.latest = Some(wire);
            return Ok(wire);
        };

        let latest_i128 = i128::from(latest);
        let epoch = latest_i128 / self.modulus * self.modulus;
        let center = epoch + i128::from(wire);
        let candidates = [center - self.modulus, center, center + self.modulus];
        let candidate = candidates
            .into_iter()
            .filter(|value| (0..=i128::from(u64::MAX)).contains(value))
            .min_by_key(|value| {
                let distance = (*value - latest_i128).abs();
                (distance, core::cmp::Reverse(*value))
            })
            .expect("the current sequence epoch always has a representable candidate")
            as u64;

        if candidate < latest.saturating_sub(self.maximum_reordering) {
            return Err(SequenceError::TooOld {
                candidate,
                latest,
                maximum_reordering: self.maximum_reordering,
            });
        }
        if candidate > latest {
            self.latest = Some(candidate);
        }
        Ok(candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    fn eight_bit_config() -> ValidatedConfig {
        Config {
            encoding_window: 4,
            decoding_window: 8,
            source_packets_per_repair: 2,
            recoding_window: 4,
            symbol_len: 16,
            sequence_bits: 8,
            max_reordering: 16,
        }
        .validate()
        .unwrap()
    }

    #[test]
    fn unwraps_forward_across_wrap() {
        let mut unwrapper = SequenceUnwrapper::new(&eight_bit_config());
        assert_eq!(unwrapper.unwrap(250), Ok(250));
        assert_eq!(unwrapper.unwrap(255), Ok(255));
        assert_eq!(unwrapper.unwrap(0), Ok(256));
        assert_eq!(unwrapper.unwrap(4), Ok(260));
    }

    #[test]
    fn accepts_bounded_reordering_across_wrap() {
        let mut unwrapper = SequenceUnwrapper::new(&eight_bit_config());
        assert_eq!(unwrapper.unwrap(250), Ok(250));
        assert_eq!(unwrapper.unwrap(4), Ok(260));
        assert_eq!(unwrapper.unwrap(255), Ok(255));
        assert_eq!(unwrapper.latest(), Some(260));
    }

    #[test]
    fn rejects_excessively_old_value_without_changing_latest() {
        let mut unwrapper = SequenceUnwrapper::new(&eight_bit_config());
        assert_eq!(unwrapper.unwrap(100), Ok(100));
        assert_eq!(unwrapper.unwrap(120), Ok(120));
        assert!(matches!(
            unwrapper.unwrap(100),
            Err(SequenceError::TooOld { .. })
        ));
        assert_eq!(unwrapper.latest(), Some(120));
    }

    #[test]
    fn rejects_wire_value_outside_configured_width() {
        let mut unwrapper = SequenceUnwrapper::new(&eight_bit_config());
        assert!(matches!(
            unwrapper.unwrap(256),
            Err(SequenceError::WireValueOutOfRange { .. })
        ));
    }
}
