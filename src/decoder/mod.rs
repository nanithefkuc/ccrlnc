//! Incremental and dense decoding APIs.

mod basis;
mod dense;
mod streaming;
mod types;

pub use dense::DenseDecoder;
pub use streaming::IncrementalDecoder;
pub use types::{DecoderEvent, DecoderInnovation, DecoderStatus, DecoderUpdate};
