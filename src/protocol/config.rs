//! CCRLNC configuration and validation.

use crate::error::ConfigError;

/// Number of elements in GF(256).
pub const FIELD_SIZE: usize = 256;

/// Conservative maximum decoding-window width.
pub const MAX_DECODING_WINDOW: usize = 128;

/// Algebraic and protocol parameters that identify one coding context.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct CodingContext {
    encoding_window: usize,
    decoding_window: usize,
    source_packets_per_repair: usize,
    recoding_window: usize,
    symbol_len: usize,
    sequence_bits: u8,
    max_reordering: usize,
}

impl CodingContext {
    /// Number of source symbols in a source-generated repair.
    pub const fn encoding_window(self) -> usize {
        self.encoding_window
    }

    /// Number of systematic packets between source-generated repairs.
    pub const fn source_packets_per_repair(self) -> usize {
        self.source_packets_per_repair
    }
}

/// User-provided CCRLNC configuration.
///
/// Call [`Config::validate`] before constructing coding state. The validated
/// type exposes the same values while guaranteeing all Phase 1 invariants.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    /// Number of source symbols in a source-generated repair.
    pub encoding_window: usize,
    /// Number of source coordinates retained by a decoder.
    pub decoding_window: usize,
    /// Number of systematic packets transmitted between source repairs.
    pub source_packets_per_repair: usize,
    /// Maximum coordinate span of an intermediate-node recoded packet.
    pub recoding_window: usize,
    /// Payload bytes in each symbol.
    pub symbol_len: usize,
    /// Width of wrapped source sequence numbers on the wire.
    pub sequence_bits: u8,
    /// Maximum accepted backward sequence distance.
    pub max_reordering: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            encoding_window: 64,
            decoding_window: 96,
            source_packets_per_repair: 2,
            recoding_window: 64,
            symbol_len: 1400,
            sequence_bits: 32,
            max_reordering: 32,
        }
    }
}

impl Config {
    /// Validate the configuration and derive finite-field capacity bounds.
    pub fn validate(&self) -> Result<ValidatedConfig, ConfigError> {
        if self.encoding_window == 0 {
            return Err(ConfigError::ZeroEncodingWindow);
        }
        if self.decoding_window < self.encoding_window {
            return Err(ConfigError::DecodingWindowTooSmall {
                encoding: self.encoding_window,
                decoding: self.decoding_window,
            });
        }
        if self.decoding_window > MAX_DECODING_WINDOW {
            return Err(ConfigError::DecodingWindowTooLarge {
                decoding: self.decoding_window,
                maximum: MAX_DECODING_WINDOW,
            });
        }
        if self.source_packets_per_repair == 0 {
            return Err(ConfigError::ZeroSourcePacketsPerRepair);
        }
        if self.source_packets_per_repair > self.encoding_window {
            return Err(ConfigError::SourcePacketsPerRepairTooLarge {
                interval: self.source_packets_per_repair,
                encoding: self.encoding_window,
            });
        }
        if self.symbol_len == 0 {
            return Err(ConfigError::ZeroSymbolLength);
        }
        if self.recoding_window < self.encoding_window {
            return Err(ConfigError::RecodingWindowTooSmall {
                recoding: self.recoding_window,
                encoding: self.encoding_window,
            });
        }
        if self.recoding_window > self.decoding_window {
            return Err(ConfigError::RecodingWindowTooLarge {
                recoding: self.recoding_window,
                decoding: self.decoding_window,
            });
        }
        if !(2..=64).contains(&self.sequence_bits) {
            return Err(ConfigError::InvalidSequenceBits {
                bits: self.sequence_bits,
            });
        }

        let live_span = self
            .decoding_window
            .checked_add(self.max_reordering)
            .and_then(|value| value.checked_add(1))
            .ok_or(ConfigError::ArithmeticOverflow)?;
        let required_sequence_space = (live_span as u128)
            .checked_mul(2)
            .ok_or(ConfigError::ArithmeticOverflow)?;
        let sequence_space = 1u128 << self.sequence_bits;
        if sequence_space < required_sequence_space {
            return Err(ConfigError::SequenceSpaceTooSmall {
                space: sequence_space,
                required: required_sequence_space,
            });
        }

        let repair_numerator = self
            .decoding_window
            .checked_add(self.max_reordering)
            .and_then(|value| value.checked_add(self.source_packets_per_repair - 1))
            .ok_or(ConfigError::ArithmeticOverflow)?;
        let live_repair_identifiers = repair_numerator / self.source_packets_per_repair + 1;
        let repair_identifier_count = FIELD_SIZE - self.decoding_window;
        if live_repair_identifiers > repair_identifier_count {
            return Err(ConfigError::CauchyIdentifierCapacity {
                required_repairs: live_repair_identifiers,
                available_repairs: repair_identifier_count,
            });
        }

        Ok(ValidatedConfig {
            encoding_window: self.encoding_window,
            decoding_window: self.decoding_window,
            source_packets_per_repair: self.source_packets_per_repair,
            recoding_window: self.recoding_window,
            symbol_len: self.symbol_len,
            sequence_bits: self.sequence_bits,
            max_reordering: self.max_reordering,
            source_identifier_count: self.decoding_window,
            repair_identifier_count,
            live_repair_identifiers,
        })
    }
}

/// A CCRLNC configuration whose window and GF(256) invariants are validated.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidatedConfig {
    encoding_window: usize,
    decoding_window: usize,
    source_packets_per_repair: usize,
    recoding_window: usize,
    symbol_len: usize,
    sequence_bits: u8,
    max_reordering: usize,
    source_identifier_count: usize,
    repair_identifier_count: usize,
    live_repair_identifiers: usize,
}

impl ValidatedConfig {
    /// Compact identity carried by packets from this coding context.
    pub const fn context(&self) -> CodingContext {
        CodingContext {
            encoding_window: self.encoding_window,
            decoding_window: self.decoding_window,
            source_packets_per_repair: self.source_packets_per_repair,
            recoding_window: self.recoding_window,
            symbol_len: self.symbol_len,
            sequence_bits: self.sequence_bits,
            max_reordering: self.max_reordering,
        }
    }

    /// Number of source symbols in a source-generated repair.
    pub const fn encoding_window(&self) -> usize {
        self.encoding_window
    }

    /// Number of active decoder source coordinates.
    pub const fn decoding_window(&self) -> usize {
        self.decoding_window
    }

    /// Number of systematic packets transmitted between source repairs.
    pub const fn source_packets_per_repair(&self) -> usize {
        self.source_packets_per_repair
    }

    /// Maximum coordinate span of a recoded packet.
    pub const fn recoding_window(&self) -> usize {
        self.recoding_window
    }

    /// Payload bytes in each symbol.
    pub const fn symbol_len(&self) -> usize {
        self.symbol_len
    }

    /// Width of wrapped wire sequence numbers.
    pub const fn sequence_bits(&self) -> u8 {
        self.sequence_bits
    }

    /// Maximum accepted backward sequence distance.
    pub const fn max_reordering(&self) -> usize {
        self.max_reordering
    }

    /// Number of field elements reserved for active source coordinates.
    pub const fn source_identifier_count(&self) -> usize {
        self.source_identifier_count
    }

    /// Number of field elements reserved for source-generated repairs.
    pub const fn repair_identifier_count(&self) -> usize {
        self.repair_identifier_count
    }

    /// Conservative maximum number of simultaneously live repair identifiers.
    pub const fn live_repair_identifiers(&self) -> usize {
        self.live_repair_identifiers
    }

    /// Number of distinct wrapped sequence values.
    pub const fn sequence_space(&self) -> u128 {
        1u128 << self.sequence_bits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_balanced_profile() {
        let config = Config::default().validate().unwrap();
        assert_eq!(config.encoding_window(), 64);
        assert_eq!(config.decoding_window(), 96);
        assert_eq!(config.recoding_window(), 64);
        assert_eq!(config.source_identifier_count(), 96);
        assert_eq!(config.repair_identifier_count(), 160);
    }

    #[test]
    fn rejects_each_window_ordering_violation() {
        let config = Config {
            encoding_window: 0,
            ..Config::default()
        };
        assert_eq!(config.validate(), Err(ConfigError::ZeroEncodingWindow));

        let config = Config {
            decoding_window: 63,
            ..Config::default()
        };
        assert!(matches!(
            config.validate(),
            Err(ConfigError::DecodingWindowTooSmall { .. })
        ));

        let config = Config {
            decoding_window: 129,
            ..Config::default()
        };
        assert!(matches!(
            config.validate(),
            Err(ConfigError::DecodingWindowTooLarge { .. })
        ));
    }

    #[test]
    fn rejects_insufficient_identifier_capacity() {
        let config = Config {
            encoding_window: 64,
            decoding_window: 128,
            source_packets_per_repair: 1,
            recoding_window: 64,
            symbol_len: 1400,
            sequence_bits: 32,
            max_reordering: 1,
        };
        assert!(matches!(
            config.validate(),
            Err(ConfigError::CauchyIdentifierCapacity { .. })
        ));
    }

    #[test]
    fn rejects_repair_interval_larger_than_encoding_window() {
        let config = Config {
            encoding_window: 4,
            source_packets_per_repair: 5,
            recoding_window: 4,
            ..Config::default()
        };
        assert_eq!(
            config.validate(),
            Err(ConfigError::SourcePacketsPerRepairTooLarge {
                interval: 5,
                encoding: 4,
            })
        );
    }

    #[test]
    fn rejects_ambiguous_sequence_space() {
        let config = Config {
            encoding_window: 4,
            decoding_window: 4,
            source_packets_per_repair: 2,
            recoding_window: 4,
            symbol_len: 8,
            sequence_bits: 3,
            max_reordering: 1,
        };
        assert!(matches!(
            config.validate(),
            Err(ConfigError::SequenceSpaceTooSmall { .. })
        ));
    }

    #[test]
    fn rejects_remaining_invalid_values_and_exposes_capacity_bounds() {
        assert_eq!(
            Config {
                source_packets_per_repair: 0,
                ..Config::default()
            }
            .validate(),
            Err(ConfigError::ZeroSourcePacketsPerRepair)
        );
        assert_eq!(
            Config {
                symbol_len: 0,
                ..Config::default()
            }
            .validate(),
            Err(ConfigError::ZeroSymbolLength)
        );
        assert!(matches!(
            Config {
                recoding_window: 63,
                ..Config::default()
            }
            .validate(),
            Err(ConfigError::RecodingWindowTooSmall { .. })
        ));
        assert!(matches!(
            Config {
                recoding_window: 97,
                ..Config::default()
            }
            .validate(),
            Err(ConfigError::RecodingWindowTooLarge { .. })
        ));
        assert!(matches!(
            Config {
                sequence_bits: 1,
                ..Config::default()
            }
            .validate(),
            Err(ConfigError::InvalidSequenceBits { bits: 1 })
        ));
        assert_eq!(
            Config {
                max_reordering: usize::MAX,
                ..Config::default()
            }
            .validate(),
            Err(ConfigError::ArithmeticOverflow)
        );

        let config = Config::default().validate().unwrap();
        assert_eq!(config.context().encoding_window(), 64);
        assert_eq!(config.context().source_packets_per_repair(), 2);
        assert_eq!(config.sequence_space(), 1u128 << 32);
        assert_eq!(config.live_repair_identifiers(), 65);
    }
}
