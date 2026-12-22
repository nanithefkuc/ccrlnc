> [!WARNING]
> This library was made with the help of AI. While the library has tests
> to check for regressions, things may break. Audit the code yourself, or
> with your own agent before using.

# CCRLNC

CCRLNC is a `no_std` (`alloc`) Rust library implementing Cauchy-Caterpillar
random linear network coding: a systematic, finite sliding-window code over
GF(256). It emits source packets unchanged, generates deterministic
Cauchy-coded repairs, incrementally decodes received equations, and supports
recoding at intermediate nodes.

Field arithmetic and SIMD byte-buffer kernels come internally from `fgf` over
the AES/Rijndael polynomial (`0x11B`, generator `0x03`). Incremental echelon
elimination and dense batch solves come internally from `gfm`. Library code
enforces `#![forbid(unsafe_code)]`, and neither `fgf` nor `gfm` types appear in
the public API.

Packet serialization and transport are left to the caller.

> FEC provides erasure protection only. It does not authenticate data: a
> corrupted or malicious packet contaminates recovered symbols. Verify
> integrity out of band.

## API Surface

Every stable public item has one canonical path at the crate root `ccrlnc::*`:

- **Algebra:** `Gf256` (opaque AES/Rijndael GF(256) element), `CauchyAllocator`.
- **Protocol:** `FIELD_SIZE`, `MAX_DECODING_WINDOW`, `Config`,
  `ValidatedConfig`, `CodingContext`, `SequenceUnwrapper`, `SystematicPacket`,
  `SourceRepairPacket`, `SourcePacket`, `RecodedPacket`, `PacketEquation`.
- **Coding state:** `SourceEncoder`, `IncrementalDecoder`, `DenseDecoder`,
  `Recoder`, `Innovation`, `DecoderEvent`, `DecoderEventRef`, `DecoderStatus`,
  `DecoderUpdate`, `RecoderUpdate`.
- **Errors:** `ConfigError`, `PacketError`, `EncodeError`, `DecodeError`,
  `BasisError`, `DecoderError`, `RecodeError`, `SequenceError` (all
  `#[non_exhaustive]`, implementing `core::error::Error`).

## Requirements

- Rust 1.93 or later (edition 2024)
- Runtime dependencies: `fgf` `4.5` and `gfm` `2.3` (`alloc`-capable; `std`
  and `simd` are enabled by default)

## Features

- `default = ["std", "simd"]`
- `std` — enables `std` support in `fgf` and `gfm`.
- `simd` — implies `std`; enables runtime-dispatched SIMD kernels.
- `simd512` — implies `simd`; enables opt-in AVX-512 kernels on capable hosts.

## Usage

```rust
use ccrlnc::{Config, DecoderEvent, IncrementalDecoder, SourceEncoder};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::default().validate()?;
    let payload = vec![0x42; config.symbol_len()];

    let mut encoder = SourceEncoder::new(config.clone());
    let packet = encoder.push_source(&payload)?;

    let mut decoder = IncrementalDecoder::new(config);
    let update = decoder.push_systematic(&packet)?;
    assert_eq!(
        update.events,
        vec![DecoderEvent::Decoded {
            source_sequence: 0,
            payload,
        }],
    );
    Ok(())
}
```

For zero-allocation steady-state operation, use the borrowed/raw methods:

- `SourceEncoder::push_source_raw` and `SourceEncoder::generate_repair_into`
- `IncrementalDecoder::push_*_with` and `IncrementalDecoder::push_*_raw_with`
  (delivering borrowed `DecoderEventRef<'_>` events)
- `Recoder::push_*_raw` and `Recoder::recode_into`

Steady-state zero allocation is verified with a counting `GlobalAlloc` in
`tests/zero_alloc.rs`.

## Benchmarks

See [BENCHMARKS.md](BENCHMARKS.md) for measured native performance, paired
migration comparisons, and competitor status.

## Build And Verify

```sh
just doctor
just test
just validate
```

## License

MIT. See [LICENSE](LICENSE).
