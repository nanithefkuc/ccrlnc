//! Errors produced by configuration, protocol, and coding operations.

use core::fmt;

use crate::protocol::CodingContext;

/// A configuration violates a CCRLNC invariant.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfigError {
    /// The encoding window must be nonzero.
    ZeroEncodingWindow,
    /// The decoding window must contain the encoding window.
    DecodingWindowTooSmall {
        /// Requested encoding window width.
        encoding: usize,
        /// Requested decoding window width.
        decoding: usize,
    },
    /// The decoding window exceeds the conservative GF(256) limit.
    DecodingWindowTooLarge {
        /// Requested decoding window width.
        decoding: usize,
        /// Maximum supported decoding window width.
        maximum: usize,
    },
    /// At least one systematic packet must precede each source repair.
    ZeroSourcePacketsPerRepair,
    /// The repair interval must fit inside the encoding window.
    SourcePacketsPerRepairTooLarge {
        /// Requested systematic packets per repair.
        interval: usize,
        /// Requested encoding window width.
        encoding: usize,
    },
    /// Symbols must contain at least one byte.
    ZeroSymbolLength,
    /// The recoding window must contain a source repair window.
    RecodingWindowTooSmall {
        /// Requested recoding window width.
        recoding: usize,
        /// Requested encoding window width.
        encoding: usize,
    },
    /// The recoding window must fit in the decoding window.
    RecodingWindowTooLarge {
        /// Requested recoding window width.
        recoding: usize,
        /// Requested decoding window width.
        decoding: usize,
    },
    /// Wrapped sequence numbers must use between 2 and 64 bits.
    InvalidSequenceBits {
        /// Requested wire sequence-number width in bits.
        bits: u8,
    },
    /// The sequence space cannot distinguish the configured live interval.
    SequenceSpaceTooSmall {
        /// Available wrapped sequence-number modulus (`2^sequence_bits`).
        space: u128,
        /// Minimum modulus required to disambiguate the live interval.
        required: u128,
    },
    /// There are too few disjoint repair identifiers for the live schedule.
    CauchyIdentifierCapacity {
        /// Conservative count of simultaneously live repair identifiers.
        required_repairs: usize,
        /// Remaining GF(256) elements available for repair identifiers.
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

impl core::error::Error for ConfigError {}

/// A packet equation is malformed for its coding context.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PacketError {
    /// The packet and consumer use different negotiated coding parameters.
    ContextMismatch {
        /// Coding context configured on the receiver or encoder.
        expected: CodingContext,
        /// Coding context carried by the packet or allocator.
        actual: CodingContext,
    },
    /// A transmitted equation must contain at least one coefficient.
    EmptyCoefficients,
    /// A transmitted equation cannot have an all-zero coding vector.
    ZeroCodingVector,
    /// The coding-vector span exceeds the configured recoding window.
    SupportTooWide {
        /// Coefficient vector length supplied by the caller.
        span: usize,
        /// Maximum supported span (`recoding_window`).
        maximum: usize,
    },
    /// Payload length differs from the configured symbol length.
    WrongPayloadLength {
        /// Configured symbol length in bytes.
        expected: usize,
        /// Payload length supplied by the caller in bytes.
        actual: usize,
    },
    /// The final represented source sequence would overflow `u64`.
    SequenceOverflow,
    /// Finite support must begin and end with a nonzero coefficient.
    ZeroBoundaryCoefficient,
    /// A source repair endpoint does not occur on the configured schedule.
    InvalidRepairEndpoint {
        /// Repair endpoint sequence number supplied by the caller.
        endpoint: u64,
        /// Configured systematic packets between source repairs.
        source_packets_per_repair: usize,
    },
}

impl fmt::Display for PacketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid packet equation: {self:?}")
    }
}

impl core::error::Error for PacketError {}

/// The source encoder cannot accept or emit the requested packet.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EncodeError {
    /// Payload length differs from the configured symbol length.
    WrongPayloadLength {
        /// Configured symbol length in bytes.
        expected: usize,
        /// Payload or output buffer length supplied by the caller in bytes.
        actual: usize,
    },
    /// A scheduled repair must be generated before accepting another source.
    RepairPending {
        /// Endpoint sequence number of the repair that must be emitted first.
        endpoint: u64,
    },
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

impl core::error::Error for EncodeError {}

/// The dense decoder cannot solve the requested source interval.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DecodeError {
    /// An equation belongs to a different coding context.
    ContextMismatch {
        /// Coding context configured for the solve.
        expected: CodingContext,
        /// Coding context carried by an input equation.
        actual: CodingContext,
    },
    /// At least one source coordinate must be requested.
    ZeroSourceCount,
    /// The target interval exceeds the configured decoding window.
    TooManySources {
        /// Requested number of target source coordinates.
        count: usize,
        /// Maximum supported count (`decoding_window`).
        maximum: usize,
    },
    /// The target source interval would exceed `u64`.
    TargetSequenceOverflow,
    /// An equation has a nonzero coefficient outside the target interval.
    NonzeroOutsideTarget {
        /// Absolute source coordinate outside the target interval.
        source_sequence: u64,
    },
    /// An equation was built for a different symbol length.
    WrongPayloadLength {
        /// Configured symbol length in bytes.
        expected: usize,
        /// Payload length carried by an input equation in bytes.
        actual: usize,
    },
    /// The supplied equations do not span every requested source coordinate.
    InsufficientRank {
        /// Achieved matrix rank.
        rank: usize,
        /// Required full rank (`source_count`).
        required: usize,
    },
    /// A zero coding row reduced to a nonzero payload.
    InconsistentEquation,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "dense decoding failed: {self:?}")
    }
}

impl core::error::Error for DecodeError {}

/// An equation cannot be represented by an incremental sliding-window basis.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BasisError {
    /// The represented inclusive absolute source interval would overflow `u64`.
    WindowSequenceOverflow,
    /// An equation payload or output buffer differs from the basis symbol length.
    WrongPayloadLength {
        /// Configured symbol length in bytes.
        expected: usize,
        /// Buffer length supplied by the caller in bytes.
        actual: usize,
    },
    /// An equation has a nonzero coefficient outside the active basis window.
    NonzeroOutsideWindow {
        /// Absolute source coordinate outside the active basis window.
        source_sequence: u64,
    },
}

impl fmt::Display for BasisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "incremental basis operation failed: {self:?}")
    }
}

impl core::error::Error for BasisError {}

/// A streaming decoder could not process an incoming equation.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DecoderError {
    /// Expanding or validating a packet failed.
    Packet(PacketError),
    /// Updating the aligned equation basis failed.
    Basis(BasisError),
}

impl fmt::Display for DecoderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "incremental decoding failed: {self:?}")
    }
}

impl core::error::Error for DecoderError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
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
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RecodeError {
    /// Expanding, validating, or constructing a packet failed.
    Packet(PacketError),
    /// Updating or emitting from the recoder's innovative basis failed.
    Basis(BasisError),
    /// One mixing coefficient is required for every retained basis row.
    WrongCoefficientCount {
        /// Number of retained basis rows (`rank()`).
        expected: usize,
        /// Number of mixing weights supplied by the caller.
        actual: usize,
    },
    /// All mixing coefficients were zero, or the weighted sum cancelled out.
    ZeroCombination,
}

impl fmt::Display for RecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "recoding failed: {self:?}")
    }
}

impl core::error::Error for RecodeError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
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
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SequenceError {
    /// The wire value does not fit the configured sequence-number width.
    WireValueOutOfRange {
        /// Wire sequence value supplied by the caller.
        value: u64,
        /// Configured sequence-number width in bits.
        bits: u8,
    },
    /// The nearest unwrapped value exceeds the configured reordering bound.
    TooOld {
        /// Nearest unwrapped absolute sequence number.
        candidate: u64,
        /// Greatest absolute sequence number previously accepted.
        latest: u64,
        /// Configured maximum backward sequence distance.
        maximum_reordering: u64,
    },
}

impl fmt::Display for SequenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid sequence number: {self:?}")
    }
}

impl core::error::Error for SequenceError {}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;
    use core::error::Error as _;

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
            BasisError::WindowSequenceOverflow
                .to_string()
                .starts_with("incremental basis operation failed:")
        );
        assert!(
            DecoderError::from(BasisError::WindowSequenceOverflow)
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
        let decoder_basis = DecoderError::from(BasisError::WindowSequenceOverflow);
        let recoder_packet = RecodeError::from(PacketError::EmptyCoefficients);
        let recoder_basis = RecodeError::from(BasisError::WindowSequenceOverflow);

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
