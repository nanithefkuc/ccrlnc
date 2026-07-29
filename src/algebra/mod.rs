//! Finite-field arithmetic and deterministic coding coefficients.

pub mod cauchy;

pub use cauchy::CauchyAllocator;
pub use fff::gf8::Elem as Gf256;
