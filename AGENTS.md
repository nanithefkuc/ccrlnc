# AGENTS.md — `ccrlnc`

Crate-local authority for `ccrlnc` (Cauchy-Caterpillar random linear network
coding over GF(256)). Shared ecosystem rules live in `../AGENTS.md`,
`../RULES.md`, and `../CONTRIBUTING.md`.

- **Unsafe residue ledger:** `UNSAFE.md`
- **Tooling scripts & constants:** `scripts/common.sh` (`scripts/{api,bench,checks,coverage,release-preflight}.sh`)

## Scope & Ownership

`ccrlnc` owns validated sliding-window protocol configuration, wrapped
sequence unwrapping, periodic Standard Cauchy coefficient pools, packet
equations, the on-demand circular-slab source encoder, the incremental
decoder (with fixed-capacity reorder ring), the dense oracle decoder, and the
intermediate-node recoder. GF(256) arithmetic and SIMD byte-buffer kernels
come from `fgf` (`FiniteField<2, 8, Polynomial<AES>>`, polynomial `0x11B`,
generator `0x03`); incremental echelon reduction and dense PLE solves come
from `gfm`. Library code enforces `#![forbid(unsafe_code)]`; neither `fgf` nor
`gfm` appears in the public API.

## Toolchain, Dependencies & Feature Matrix

- Package: `ccrlnc` (published to crates.io; MIT license). Current tree stays
  at `version = "0.2.0"` until the dedicated `release/0.3.0` PR (`U9`).
- MSRV: Rust `1.93`, edition `2024`, `#![cfg_attr(not(feature = "std"), no_std)]`
  + `alloc`, `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`,
  `#![warn(missing_debug_implementations)]`.
- Runtime dependencies (SemVer caret floors per `U4`, `default-features = false`,
  `features = ["alloc"]`):
  - `fgf = "4.5.0"`
  - `gfm = "2.3.0"`
- Dev-dependencies: `wchannel` (`tag = "v0.2.1"`, `U8`), `criterion = "0.8.2"`
  (non-wasm).
- Features:
  - `default = ["std", "simd"]`
  - `std` — forwards `std` to `fgf`, `gfm`.
  - `simd` — implies `std`; forwards runtime-dispatched SIMD to `fgf`, `gfm`.
  - `simd512` — implies `simd`; forwards opt-in AVX-512 to `fgf`, `gfm`.

## Closed Public Module Surface (`A1`, `A2`)

Every internal module is private; every stable public item has exactly one
canonical path at the crate root `ccrlnc::*` (enforced by `scripts/api.sh` with
`API_PATHS_MODE="enforce"`):

| Area | Canonical Crate-Root Items |
| --- | --- |
| Algebra | `Gf256`, `CauchyAllocator` |
| Protocol | `FIELD_SIZE`, `MAX_DECODING_WINDOW`, `Config`, `ValidatedConfig`, `CodingContext`, `SequenceUnwrapper`, `SystematicPacket`, `SourceRepairPacket`, `SourcePacket`, `RecodedPacket`, `PacketEquation` |
| Basis verdict | `Innovation` |
| Encoder | `SourceEncoder` |
| Decoder | `DenseDecoder`, `IncrementalDecoder`, `DecoderEvent`, `DecoderEventRef`, `DecoderStatus`, `DecoderUpdate` |
| Recoder | `Recoder`, `RecoderUpdate` |
| Errors | `ConfigError`, `PacketError`, `EncodeError`, `DecodeError`, `BasisError`, `DecoderError`, `RecodeError`, `SequenceError` (all `#[non_exhaustive]`, unconditional `core::error::Error`) |

## Error Classification (`A3`)

| Condition | Mechanism |
| --- | --- |
| Field polynomial `0x11B` / generator `0x03` mismatch | Compile-time const assert in `src/algebra.rs` |
| Invalid window ordering, repair interval, symbol len, sequence bits/space, Cauchy capacity, overflow | `Result<_, ConfigError>` |
| Mismatched coding context, empty/zero/overwide/non-trimmed vector, wrong payload length, overflow, off-schedule repair endpoint | `Result<_, PacketError>` |
| Wrong payload/buffer len, repair pending/not due, sequence exhausted | `Result<_, EncodeError>` |
| Context mismatch, zero/too many sources, overflow, out-of-target nonzero, wrong payload len, inconsistent equation, insufficient rank | `Result<_, DecodeError>` (inconsistency takes precedence over rank deficiency) |
| Window overflow, wrong payload/output len, nonzero outside active window | `Result<_, BasisError>` |
| Streaming decoder / recoder failures | `Result<_, DecoderError>` / `Result<_, RecodeError>` wrapping `PacketError` / `BasisError` (`source()` preserved) |
| Wire sequence out of range or older than `max_reordering` | `Result<_, SequenceError>` |

## Domain Invariants & Wire Determinism

- **Wire freeze:** `tests/interop.rs` checks all 256×256 GF(256) `0x11B` pairs
  and inversions against a Russian-peasant oracle and asserts frozen FNV-64
  fingerprints for `CauchyAllocator`, `SourceEncoder`, and 2-hop `Recoder`.
- **Zero-alloc steady state (`A4`):** `SourceEncoder::{push_source_raw, generate_repair_into}`,
  `IncrementalDecoder::push_*_raw_with`, and `Recoder::{push_*_raw, recode_into}`
  perform zero heap allocations in steady state, verified by `tests/zero_alloc.rs`.
- **Total field inverse:** `Gf256::inv(Gf256::ZERO) == Gf256::ZERO` and
  `x / Gf256::ZERO == Gf256::ZERO`. Arithmetic is variable-time.
- **No `mod.rs`:** Parent modules live in module-named `.rs` files (`src/<name>.rs`).

## Tooling Quick Start (`U1`, `B1–B5`)

Run all commands on a remote compute node (`U1`); run `just --list` for the
exact surface:

```sh
just doctor
just test                     # --all-features (nextest when available)
just test tiers               # SIMD_BACKEND in {v4x, v3_gfni_crypto, v3, v2, scalar}
just validate                 # lint + deps + doc + default/doctests + miri + coverage (>=95%)
just validate <check>         # lint, doc, doc-stable, deps, features, miri, coverage, api, msrv, cross, package, publish-dry, release
just api-update               # rewrite committed api/ inventory (authorized API change only)
just bench <mode> [ARGS]      # run under etale-bench on a compute node (`just bench help`)
just release-preflight <X.Y.Z>
```

Never put timings or speedup claims in prose, doc comments, or commit messages
(`B5`); keep local planning notes and host aliases out of tracked files
(`U2–U3`).
