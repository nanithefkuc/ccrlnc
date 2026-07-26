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
- `encoder`, `decoder`, and `recoder`: source, receiver, and intermediate-node
  coding state.
- `error`: operation-specific error types.

The `basis` and `kernel` modules are crate-private. `basis` holds the shared
forward-echelon window machinery behind `IncrementalDecoder` and `Recoder`;
`kernel` holds architecture-dispatched payload operations. Root-level
re-exports provide the main application API.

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

It writes CSV measurements for systematic decoding, 10%-loss decoding,
steady-state source encoding, and the three recoder paths. Each result is the
median of seven samples, with 32 repetitions per sample. Timings depend on the
target CPU, compiler, and build settings; record those details alongside
benchmark output when comparing revisions.

Measured baseline (Intel Core Ultra 7 258V, Rust 1.93.0, Linux, release
profile, pinned to one core):

| Benchmark | Median ns/item | Items/s |
| --- | ---: | ---: |
| Systematic decoder | 235.6 | 4,244,482 |
| Decoder, 10% loss | 967.2 | 1,033,912 |
| Encoder steady state | 784.1 | 1,275,347 |
| Systematic recoder | 46.7 | 21,413,276 |
| Recoder, 10% loss | 799.9 | 1,250,156 |
| Recoder, mix and emit | 1,654.1 | 604,564 |

## Publishing

Before a release, run:

```sh
cargo package
cargo publish --dry-run
```

Add the canonical repository URL to the package metadata before publishing.

## License

MIT.
