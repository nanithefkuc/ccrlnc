//! Whether an accepted equation changed a retained coding basis.

/// Effect of one incoming equation on a decoder or recoder basis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Innovation {
    /// The equation introduced a new absolute pivot coordinate.
    Innovative {
        /// Absolute source coordinate of the new pivot.
        pivot_source: u64,
    },
    /// The equation was a linear combination of retained rows.
    Dependent,
    /// The coding vector was dependent but its payload contradicted the basis.
    Inconsistent,
}
