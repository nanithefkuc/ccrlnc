//! Errors produced by configuration and foundational protocol types.

use core::fmt;

use crate::protocol::CodingContext;

/// A configuration violates a CCRLNC invariant.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfigError {
    /// The encoding window must be nonzero.
    ZeroEncodingWindow,
    /// The decoding window must contain the encoding window.
    DecodingWindowTooSmall { encoding: usize, decoding: usize },
    /// The decoding window exceeds the conservative GF(256) limit.
    DecodingWindowTooLarge { decoding: usize, maximum: usize },
    /// At least one systematic packet must precede each source repair.
    ZeroSourcePacketsPerRepair,
    /// The repair interval must fit inside the encoding window.
    SourcePacketsPerRepairTooLarge { interval: usize, encoding: usize },
    /// Symbols must contain at least one byte.
    ZeroSymbolLength,
    /// The recoding window must contain a source repair window.
    RecodingWindowTooSmall { recoding: usize, encoding: usize },
    /// The recoding window must fit in the decoding window.
    RecodingWindowTooLarge { recoding: usize, decoding: usize },
    /// Wrapped sequence numbers must use between 2 and 64 bits.
    InvalidSequenceBits { bits: u8 },
    /// The sequence space cannot distinguish the configured live interval.
    SequenceSpaceTooSmall { space: u128, required: u128 },
    /// There are too few disjoint repair identifiers for the live schedule.
    CauchyIdentifierCapacity {
        required_repairs: usize,
        available_repairs: usize,
    },
    /// A derived configuration quantity overflowed `usize`.
    ArithmeticOverflow,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid CCRLNC configuration: {self:?}")
    }
}

impl std::error::Error for ConfigError {}

/// A packet equation is malformed for its coding context.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PacketError {
    /// The packet and consumer use different negotiated coding parameters.
    ContextMismatch {
        expected: CodingContext,
        actual: CodingContext,
    },
    /// A transmitted equation must contain at least one coefficient.
    EmptyCoefficients,
    /// A transmitted equation cannot have an all-zero coding vector.
    ZeroCodingVector,
    /// The coding-vector span exceeds the configured recoding window.
    SupportTooWide { span: usize, maximum: usize },
    /// Payload length differs from the configured symbol length.
    WrongPayloadLength { expected: usize, actual: usize },
    /// The final represented source sequence would overflow `u64`.
    SequenceOverflow,
    /// Finite support must begin and end with a nonzero coefficient.
    ZeroBoundaryCoefficient,
    /// A source repair endpoint does not occur on the configured schedule.
    InvalidRepairEndpoint {
        endpoint: u64,
        source_packets_per_repair: usize,
    },
}

impl fmt::Display for PacketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid packet equation: {self:?}")
    }
}

impl std::error::Error for PacketError {}

/// The source encoder cannot accept or emit the requested packet.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EncodeError {
    /// Payload length differs from the configured symbol length.
    WrongPayloadLength { expected: usize, actual: usize },
    /// A scheduled repair must be generated before accepting another source.
    RepairPending { endpoint: u64 },
    /// No repair is scheduled at the current source sequence.
    RepairNotDue,
    /// The absolute source sequence cannot be incremented.
    SequenceExhausted,
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "source encoding failed: {self:?}")
    }
}

impl std::error::Error for EncodeError {}

/// The dense scalar decoder cannot solve the requested source interval.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DecodeError {
    /// An equation belongs to a different coding context.
    ContextMismatch {
        expected: CodingContext,
        actual: CodingContext,
    },
    /// At least one source coordinate must be requested.
    ZeroSourceCount,
    /// The target interval exceeds the configured decoding window.
    TooManySources { count: usize, maximum: usize },
    /// The target source interval would exceed `u64`.
    TargetSequenceOverflow,
    /// An equation has a nonzero coefficient outside the target interval.
    NonzeroOutsideTarget { source_sequence: u64 },
    /// An equation was built for a different symbol length.
    WrongPayloadLength { expected: usize, actual: usize },
    /// The supplied equations do not span every requested source coordinate.
    InsufficientRank { rank: usize, required: usize },
    /// A zero coding row reduced to a nonzero payload.
    InconsistentEquation,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "dense decoding failed: {self:?}")
    }
}

impl std::error::Error for DecodeError {}

/// An equation cannot be represented by an incremental RREF basis.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BasisError {
    /// A basis must represent at least one source coordinate.
    ZeroWidth,
    /// Basis payload rows must contain at least one byte.
    ZeroSymbolLength,
    /// The represented inclusive absolute source interval would overflow `u64`.
    WindowSequenceOverflow,
    /// A basis window can only advance, never move backward.
    WindowMovesBackward { current: u64, requested: u64 },
    /// An equation payload differs from the basis symbol length.
    WrongPayloadLength { expected: usize, actual: usize },
    /// An equation has a nonzero coefficient outside the active basis window.
    NonzeroOutsideWindow { source_sequence: u64 },
    /// A dependent coding vector reduced to a nonzero payload.
    InconsistentEquation,
}

impl fmt::Display for BasisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "incremental basis operation failed: {self:?}")
    }
}

impl std::error::Error for BasisError {}

/// A streaming decoder could not process an incoming equation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DecoderError {
    /// Expanding a typed source packet failed.
    Packet(PacketError),
    /// Updating the aligned equation basis failed.
    Basis(BasisError),
}

impl fmt::Display for DecoderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "incremental decoding failed: {self:?}")
    }
}

impl std::error::Error for DecoderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Packet(error) => Some(error),
            Self::Basis(error) => Some(error),
        }
    }
}

impl From<PacketError> for DecoderError {
    fn from(error: PacketError) -> Self {
        Self::Packet(error)
    }
}

impl From<BasisError> for DecoderError {
    fn from(error: BasisError) -> Self {
        Self::Basis(error)
    }
}

/// An intermediate recoder could not accept or emit a packet.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RecodeError {
    /// Expanding or constructing a packet failed.
    Packet(PacketError),
    /// Updating the recoder's innovative basis failed.
    Basis(BasisError),
    /// One mixing coefficient is required for every retained basis row.
    WrongCoefficientCount { expected: usize, actual: usize },
    /// All mixing coefficients were zero, producing no coding equation.
    ZeroCombination,
}

impl fmt::Display for RecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "recoding failed: {self:?}")
    }
}

impl std::error::Error for RecodeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Packet(error) => Some(error),
            Self::Basis(error) => Some(error),
            Self::WrongCoefficientCount { .. } | Self::ZeroCombination => None,
        }
    }
}

impl From<PacketError> for RecodeError {
    fn from(error: PacketError) -> Self {
        Self::Packet(error)
    }
}

impl From<BasisError> for RecodeError {
    fn from(error: BasisError) -> Self {
        Self::Basis(error)
    }
}

/// A wrapped sequence number cannot be accepted by the current context.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SequenceError {
    /// The wire value does not fit the configured sequence-number width.
    WireValueOutOfRange { value: u64, bits: u8 },
    /// The nearest unwrapped value exceeds the configured reordering bound.
    TooOld {
        candidate: u64,
        latest: u64,
        maximum_reordering: u64,
    },
}

impl fmt::Display for SequenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid sequence number: {self:?}")
    }
}

impl std::error::Error for SequenceError {}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::*;

    #[test]
    fn errors_format_with_their_operation_context() {
        assert!(
            ConfigError::ZeroEncodingWindow
                .to_string()
                .starts_with("invalid CCRLNC configuration:")
        );
        assert!(
            PacketError::EmptyCoefficients
                .to_string()
                .starts_with("invalid packet equation:")
        );
        assert!(
            EncodeError::RepairNotDue
                .to_string()
                .starts_with("source encoding failed:")
        );
        assert!(
            DecodeError::ZeroSourceCount
                .to_string()
                .starts_with("dense decoding failed:")
        );
        assert!(
            BasisError::ZeroWidth
                .to_string()
                .starts_with("incremental basis operation failed:")
        );
        assert!(
            DecoderError::from(BasisError::ZeroWidth)
                .to_string()
                .starts_with("incremental decoding failed:")
        );
        assert!(
            RecodeError::ZeroCombination
                .to_string()
                .starts_with("recoding failed:")
        );
        assert!(
            SequenceError::WireValueOutOfRange { value: 4, bits: 2 }
                .to_string()
                .starts_with("invalid sequence number:")
        );
    }

    #[test]
    fn wrapper_errors_preserve_sources() {
        let decoder_packet = DecoderError::from(PacketError::EmptyCoefficients);
        let decoder_basis = DecoderError::from(BasisError::ZeroWidth);
        let recoder_packet = RecodeError::from(PacketError::EmptyCoefficients);
        let recoder_basis = RecodeError::from(BasisError::ZeroWidth);

        assert!(decoder_packet.source().is_some());
        assert!(decoder_basis.source().is_some());
        assert!(recoder_packet.source().is_some());
        assert!(recoder_basis.source().is_some());
        assert!(
            RecodeError::WrongCoefficientCount {
                expected: 1,
                actual: 0
            }
            .source()
            .is_none()
        );
        assert!(RecodeError::ZeroCombination.source().is_none());
    }
}
