//! Runtime-dispatched GF(256) payload kernels.
//!
//! Safe crate-private facade functions select an architecture backend once.
//! Architecture-local implementations contain the narrowly scoped unsafe SIMD
//! operations and document their CPU-feature invariants.

mod aarch64;
mod dispatch;
mod scalar;
mod scale_table;
mod x86;

pub(crate) use dispatch::{
    scale, xor_scaled, xor_scaled_coefficients, xor_scaled_many,
    xor_scaled_many_destinations_in_place,
};
