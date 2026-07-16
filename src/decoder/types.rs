//! Results emitted while processing streaming equations.

/// Whether an accepted equation increased decoder rank.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecoderInnovation {
    /// The equation introduced a new absolute pivot coordinate.
    Innovative { pivot_source: u64 },
    /// The equation was a linear combination of retained rows.
    Dependent,
    /// The coding vector was dependent but its payload contradicted the basis.
    Inconsistent,
}

/// One source-stream decision emitted in absolute sequence order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DecoderEvent {
    /// A source symbol became deliverable.
    Decoded {
        source_sequence: u64,
        payload: Vec<u8>,
    },
    /// A source left the decoding window before it could be reconstructed.
    Lost { source_sequence: u64 },
    /// Several consecutive sources left the decoding window unrecovered.
    LostRange { first_source: u64, end_source: u64 },
}

/// Result of processing one accepted equation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecoderUpdate {
    /// Innovation status of the incoming equation.
    pub innovation: DecoderInnovation,
    /// Basis rank after window advancement and insertion.
    pub rank: usize,
    /// Newly ordered source decisions.
    pub events: Vec<DecoderEvent>,
}

/// Allocation-free result metadata for a decoder update.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecoderStatus {
    /// Innovation status of the incoming equation.
    pub innovation: DecoderInnovation,
    /// Basis rank after window advancement and insertion.
    pub rank: usize,
}
