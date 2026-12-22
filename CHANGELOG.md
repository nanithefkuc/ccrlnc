# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-12-22

### Changed

- **BREAKING:** Replaced legacy `fff` with `fgf = "4.5.0"` (AES/Rijndael
  `FiniteField<2, 8, Polynomial<AES>>`) and `gfm = "2.3.0"`
  (`gfm::incremental::Echelon` and `gfm::dense::Ple`).
- **BREAKING:** Wrapped `fgf::Elem<Gf8>` in an opaque `#[repr(transparent)]`
  `Gf256` newtype so neither `fgf` nor `gfm` types appear in the public API.
  Added compile-time checks for reduction polynomial `0x11B` and generator
  `0x03`, plus `Display`, `Sub`, `Div`, `Neg`, `SubAssign`, `DivAssign`,
  `From<u8>`, and `From<Gf256> for u8`.
- **BREAKING:** Made all internal modules private and re-exported every stable
  public item at one canonical path at the crate root (`ccrlnc::*`). Removed
  `mod.rs` files in favor of module-named parent files.
- **BREAKING:** Marked all 8 error enums `#[non_exhaustive]`, pruned four
  unreachable `BasisError` variants (`ZeroWidth`, `ZeroSymbolLength`,
  `WindowMovesBackward`, `InconsistentEquation`), and switched all error impls
  to unconditional `core::error::Error`.
- **BREAKING:** Raised MSRV to Rust `1.93` (edition `2024`).
- Made the crate `#![cfg_attr(not(feature = "std"), no_std)]` (with `alloc`)
  and enforced `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`, and
  `#![warn(missing_debug_implementations)]`.
- Added Cargo features `default = ["std", "simd"]`, `std`, `simd`, and
  `simd512`.
- Replaced `SourceEncoder`'s `VecDeque<(u64, Arc<[u8]>)>` with a preallocated
  flat circular slab and switched repair gathers to `fgf::ops::mul_into_gather`.
- Replaced `IncrementalDecoder`'s `BTreeMap<u64, Vec<u8>>` with a
  preallocated fixed-capacity circular reorder ring and eliminated per-repair
  coefficient vector allocations.
- Standardized licensing to `MIT` (`LICENSE` replaces `LICENSE-MIT`, removed
  dangling `/LICENSE-APACHE` entry from `Cargo.toml`) and committed `Cargo.lock`.
- Replaced `benches/performance.rs` with Criterion harness `benches/codec.rs`
  and added `BENCHMARKS.md`, `UNSAFE.md`, `AGENTS.md`, `justfile`, `scripts/`,
  `api/`, and CI/publish workflows.

### Added

- `DecoderEventRef<'a>` for zero-allocation streaming decoder callbacks.
- Zero-allocation steady-state APIs:
  - `SourceEncoder::{push_source_raw, generate_repair_into}`
  - `IncrementalDecoder::{push_systematic_with, push_repair_with, push_source_packet_with, push_recoded_with, push_equation_with, push_systematic_raw_with, push_repair_raw_with, push_equation_raw_with}`
  - `Recoder::{push_systematic_raw, push_repair_raw, push_equation_raw, recode_into}`
- `Debug` implementations for `SourceEncoder`, `DenseDecoder`,
  `IncrementalDecoder`, and `Recoder`.
- `tests/interop.rs` (frozen GF(256) and wire FNV-64 fingerprints),
  `tests/zero_alloc.rs` (counting `GlobalAlloc` proof), `tests/channel.rs`
  (`wchannel` IID, Gilbert–Elliott, reordering, and two-hop recoding tests),
  and `tests/backend.rs` (`CCRLNC_REQUIRE_TIER` tier verification).

## [0.2.0] - 2026-07-26

### Changed

- Migrated GF(256) bulk operations from internal kernels to `fff` `0.1.1`.
- Added recoder forward-echelon optimization and public API shaping.

## [0.1.0] - 2026-07-26

### Added

- Initial Cauchy-Caterpillar RLNC implementation with `SourceEncoder`,
  `IncrementalDecoder`, `DenseDecoder`, `Recoder`, `CauchyAllocator`, and
  `SequenceUnwrapper`.
