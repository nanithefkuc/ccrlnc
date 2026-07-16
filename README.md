# CCRLNC

CCRLNC is a Rust library implementing Cauchy-Caterpillar random linear network
coding: a systematic, finite sliding-window code over GF(256). It emits source
packets unchanged, generates deterministic Cauchy-coded repairs, incrementally
decodes received equations, and supports recoding at intermediate nodes.

The crate is intended for applications that need bounded-memory, packet-level
erasure recovery or network coding. Packet serialization and transport are left
to the caller.

## Module Layout

- `algebra`: GF(256) arithmetic and Cauchy coefficient allocation.
- `protocol`: validated coding configuration, packet equations, and sequence
  unwrapping.
- `basis`: reusable reduced-row-echelon equation basis.
- `encoder`, `decoder`, and `recoder`: source, receiver, and intermediate-node
  coding state.
- `error`: operation-specific error types.

The `kernel` module is crate-private and contains architecture-dispatched
payload operations. Root-level re-exports provide the main application API.

## Requirements

- Rust 1.85 or later
- No runtime dependencies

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

`Config::validate` establishes the window, sequence-space, and GF(256)
capacity invariants before it can be passed to an encoder, decoder, or recoder.
`SourceEncoder` requires a repair to be generated whenever `repair_due()` is
true. Feed received `SystematicPacket`, `SourceRepairPacket`, or
`RecodedPacket` values into `IncrementalDecoder`; each update reports decoded
or irrecoverably lost source symbols in sequence order.

## Build And Verify

```sh
cargo build --release
cargo test
cargo test --doc
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
```

Generate local coverage with `cargo-llvm-cov`:

```sh
cargo install cargo-llvm-cov
cargo llvm-cov --all-targets --lcov --output-path target/lcov.info
```

The CI quality gate also runs doctests and requires at least 95% line coverage
across unit and integration tests.

Latest local coverage run: 95.14% line coverage (`cargo-llvm-cov` 0.8.5).

## Benchmarks

Run the dependency-free benchmark executable in release mode:

```sh
cargo bench --bench performance
```

It writes CSV measurements for systematic decoding, 10%-loss decoding, and
steady-state source encoding. Each result is the median of seven samples, with
32 repetitions per sample. Timings depend on the target CPU, compiler, and
build settings; record those details alongside benchmark output when comparing
revisions.

Measured baseline (Intel Core Ultra 7 258V, Rust 1.93.0, Linux, release
profile):

| Benchmark | Median ns/item | Items/s |
| --- | ---: | ---: |
| Systematic decoder | 258.11 | 3,874,274 |
| Decoder, 10% loss | 1,123.11 | 890,385 |
| Encoder steady state | 1,008.80 | 991,275 |

## Publishing

Before a release, run:

```sh
cargo package
cargo publish --dry-run
```

Add the canonical repository URL to the package metadata before publishing.

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.
