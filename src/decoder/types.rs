//! Results emitted while processing streaming equations.

use alloc::vec::Vec;

use crate::Innovation;

/// One source-stream decision emitted in absolute sequence order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DecoderEvent {
    /// A source symbol became deliverable.
    Decoded {
        /// Absolute sequence number of the decoded source symbol.
        source_sequence: u64,
        /// Recovered source symbol bytes.
        payload: Vec<u8>,
    },
    /// A source left the decoding window before it could be reconstructed.
    Lost {
        /// Absolute sequence number of the expired source symbol.
        source_sequence: u64,
    },
    /// Several consecutive sources left the decoding window unrecovered.
    LostRange {
        /// First expired absolute source sequence number (inclusive).
        first_source: u64,
        /// End of the expired absolute source interval (exclusive).
        end_source: u64,
    },
}

/// Borrowed counterpart of [`DecoderEvent`] for zero-allocation callbacks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecoderEventRef<'a> {
    /// A source symbol became deliverable.
    Decoded {
        /// Absolute sequence number of the decoded source symbol.
        source_sequence: u64,
        /// Recovered source symbol bytes borrowed for the callback call.
        payload: &'a [u8],
    },
    /// A source left the decoding window before it could be reconstructed.
    Lost {
        /// Absolute sequence number of the expired source symbol.
        source_sequence: u64,
    },
    /// Several consecutive sources left the decoding window unrecovered.
    LostRange {
        /// First expired absolute source sequence number (inclusive).
        first_source: u64,
        /// End of the expired absolute source interval (exclusive).
        end_source: u64,
    },
}

impl DecoderEventRef<'_> {
    pub(crate) fn into_owned(self) -> DecoderEvent {
        match self {
            Self::Decoded {
                source_sequence,
                payload,
            } => DecoderEvent::Decoded {
                source_sequence,
                payload: payload.to_vec(),
            },
            Self::Lost { source_sequence } => DecoderEvent::Lost { source_sequence },
            Self::LostRange {
                first_source,
                end_source,
            } => DecoderEvent::LostRange {
                first_source,
                end_source,
            },
        }
    }
}

/// Result of processing one accepted equation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecoderUpdate {
    /// Innovation status of the incoming equation.
    pub innovation: Innovation,
    /// Basis rank after window advancement and insertion.
    pub rank: usize,
    /// Newly ordered source decisions.
    pub events: Vec<DecoderEvent>,
}

/// Allocation-free result metadata for a decoder update.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecoderStatus {
    /// Innovation status of the incoming equation.
    pub innovation: Innovation,
    /// Basis rank after window advancement and insertion.
    pub rank: usize,
}
