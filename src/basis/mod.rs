//! Shared incremental-basis infrastructure for decoding and recoding.

mod innovation;
mod payload_slab;
mod window;

pub use innovation::Innovation;
pub(crate) use payload_slab::PayloadSlab;
pub(crate) use window::checked_window_last;
