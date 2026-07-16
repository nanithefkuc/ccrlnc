//! Finite-field arithmetic and deterministic coding coefficients.

pub mod cauchy;
pub mod gf256;

pub use cauchy::CauchyAllocator;
pub use gf256::Gf256;
