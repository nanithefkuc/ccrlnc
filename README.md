# CCRLNC

CCRLNC is a Rust library implementing Cauchy-Caterpillar random linear network
coding: a systematic, finite sliding-window code over GF(256). It emits source
packets unchanged, generates deterministic Cauchy-coded repairs, incrementally
decodes received equations, and supports recoding at intermediate nodes.

The crate is intended for applications that need bounded-memory, packet-level
erasure recovery or network coding. Packet serialization and transport are left
to the caller.

## Module Layout

- `algebra`: Cauchy coefficient allocation and the `fff` GF(256) element
  re-export.
- `protocol`: validated coding configuration, packet equations, and sequence
  unwrapping.
- `encoder`, `decoder`, and `recoder`: source, receiver, and intermediate-node
  coding state.
- `error`: operation-specific error types.

The `basis` module is crate-private and holds the shared forward-echelon window
machinery behind `IncrementalDecoder` and `Recoder`. Payload arithmetic uses
[`fff`](https://github.com/nanithefkuc/fff) for runtime-dispatched GF(256)
SIMD kernels. Root-level re-exports provide the main application API.

## Requirements

- Rust 1.89 or later
- `fff` 0.1.1, pinned to a Git revision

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

## Benchmarks

Run the benchmark executable in release mode:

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
| Systematic decoder | 243.6 | 4,104,799 |
| Decoder, 10% loss | 924.3 | 1,081,894 |
| Encoder steady state | 676.8 | 1,477,644 |
| Systematic recoder | 45.6 | 21,923,175 |
| Recoder, 10% loss | 754.9 | 1,324,685 |
| Recoder, mix and emit | 1,498.9 | 667,176 |

## License

MIT.
