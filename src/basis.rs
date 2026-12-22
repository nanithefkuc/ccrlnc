//! Shared incremental-basis infrastructure for decoding and recoding.

mod echelon;
mod innovation;
mod window;

pub(crate) use echelon::SlidingEchelon;
pub use innovation::Innovation;
pub(crate) use window::checked_window_last;
