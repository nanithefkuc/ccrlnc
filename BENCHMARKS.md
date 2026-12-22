# Benchmarks

## How to Read These Results

- Host order: `Intel Core i7-12700K / Intel Core i5-1135G7` (`-` means not measured).
- Direction: lower `ns/op` is better.
- Workload geometry (default `Config`): `encoding_window = 64`, `decoding_window = 96`, `source_packets_per_repair = 2`, `recoding_window = 64`, `symbol_len = 1400`, `sequence_bits = 32`, `max_reordering = 32`.
- All runs executed under exclusive isolated-core pinning (`precision` profile, `setarch -R`, `RUSTC_WRAPPER=""`).

## Hosts & Provenance

| Host | Microarchitecture | Native Best Tier | OS | Rust | Measured Revision |
| --- | --- | --- | --- | --- | --- |
| Intel Core i7-12700K | Golden Cove | `v3_gfni_crypto` | Linux 7.2.6 | `rustc 1.100.1` | `ccrlnc` migration tree (`fgf 4.5.1`, `gfm 2.3.0`) |
| Intel Core i5-1135G7 | Willow Cove | `v4x` (`simd512` feature) | Linux 7.2.7 | `rustc 1.100.1` | `ccrlnc` migration tree (`fgf 4.5.1`, `gfm 2.3.0`) |

Baseline paired comparisons measured the preceding `fff 0.1.1` (`d138202`) commit interleaved in the same exclusive reservation on each host.

## Paired Same-Session Migration Comparison (`fff 0.1.1` vs `fgf 4.5.1 + gfm 2.3.0`)

Medians of 3 interleaved rounds of the legacy 7-sample × 32-repetition harness (default `Config`, `ns/op`).

### Golden Cove (`Intel Core i7-12700K`, `v3_gfni_crypto`)

| Workload | `fff 0.1.1` (`ns/op`) | `fgf + gfm` (`v3_gfni_crypto`, `ns/op`) |
| --- | ---: | ---: |
| Decoder, systematic | 220.75 | 255.73 |
| Decoder, 10% loss | 925.90 | 905.08 |
| Encoder, steady state | 718.46 | 854.02 |
| Recoder, systematic | 41.06 | 40.52 |
| Recoder, 10% loss | 750.45 | 705.66 |
| Recoder, mix and emit | 1609.22 | 1891.90 |

### Willow Cove (`Intel Core i5-1135G7`, `v3_gfni_crypto` and `v4x`)

| Workload | `fff 0.1.1` auto (`avx512`, `ns/op`) | `fff 0.1.1` forced (`gfni`, `ns/op`) | `fgf + gfm` (`v3_gfni_crypto`, `ns/op`) | `fgf + gfm` (`v4x`, `ns/op`) |
| --- | ---: | ---: | ---: | ---: |
| Decoder, systematic | 475.02 | 476.39 | 506.25 | 510.97 |
| Decoder, 10% loss | 13288.91 | 1777.93 | 1765.19 | 1854.36 |
| Encoder, steady state | 16766.20 | 1313.32 | 1516.21 | 1488.45 |
| Recoder, systematic | 109.68 | 111.85 | 118.31 | 117.32 |
| Recoder, 10% loss | 12941.25 | 1433.93 | 1328.10 | 1646.08 |
| Recoder, mix and emit | 35759.37 | 2913.57 | 3513.28 | 3855.74 |

## Decoding-Window Sensitivity Diagnostic (`10%` loss, `ns/op`)

Standalone probe (`LOSS_STREAM_COUNT = 2048`, 7 samples × 32 repetitions) comparing `decoding_window = 64` versus `96` (`gfm 2.3.0` uses a 64-entry stack gather threshold in `Echelon::reduce_scratch`).

| Window Geometry | Path | Golden Cove `v3_gfni_crypto` (`ns/op`) | Willow Cove `v3_gfni_crypto` (`ns/op`) | Willow Cove `v4x` (`ns/op`) |
| --- | --- | ---: | ---: | ---: |
| `enc=48, dec=64, rec=48` | owned | 698.74 | 1343.89 | 1512.39 |
| `enc=48, dec=64, rec=48` | raw | 656.61 | 1272.17 | 1425.96 |
| `enc=64, dec=64, rec=64` | owned | 831.86 | 1577.82 | 1815.66 |
| `enc=64, dec=64, rec=64` | raw | 800.03 | 1500.71 | 1729.39 |
| `enc=64, dec=96, rec=64` | owned | 950.35 | 2037.95 | 2039.33 |
| `enc=64, dec=96, rec=64` | raw | 921.90 | 1967.57 | 1957.63 |

## Criterion Suite (`benches/codec.rs`, `ns/op`)

Per-item medians computed from Criterion point estimates (`SYSTEMATIC_COUNT = 4096`, `LOSS_STREAM_COUNT = 1024` / `1433` wire packets, `ENCODER_SOURCE_COUNT = 512`, `RECODE_COUNT = 1024`).

| Workload | Golden Cove `v3_gfni_crypto` (`ns/op`) | Golden Cove `scalar` (`ns/op`) | Willow Cove `v4x` (`ns/op`) | Willow Cove `v3_gfni_crypto` (`ns/op`) | Willow Cove `scalar` (`ns/op`) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Decoder, systematic (owned) | 253.2 | 253.3 | 486.6 | 489.0 | 487.7 |
| Decoder, systematic (raw) | 198.3 | 198.4 | 373.4 | 376.8 | 375.4 |
| Decoder, 10% loss (owned) | 947.5 | 13815.8 | 2100.4 | 2098.5 | 24411.7 |
| Decoder, 10% loss (raw) | 828.8 | 13772.5 | 1718.4 | 1720.9 | 24348.2 |
| Encoder, steady state (owned) | 859.6 | 28654.3 | 1505.4 | 1515.7 | 62572.3 |
| Encoder, steady state (raw) | 807.5 | 28597.7 | 1403.2 | 1425.2 | 62507.8 |
| Recoder, systematic (owned) | 39.9 | 39.5 | 72.5 | 73.8 | 71.1 |
| Recoder, systematic (raw) | 41.0 | 39.3 | 70.8 | 70.9 | 70.5 |
| Recoder, 10% loss (owned) | 698.2 | 21276.3 | 1619.5 | 1444.0 | 46503.1 |
| Recoder, 10% loss (raw) | 694.9 | 21288.9 | 1615.9 | 1391.8 | 46506.6 |
| Recoder, mix and emit (owned) | 1893.6 | 60648.4 | 3857.1 | 3532.0 | 131816.4 |
| Recoder, mix and emit (raw `recode_into`) | 1854.2 | 60578.1 | 3757.8 | 3525.2 | 131855.5 |

## Competitor Status

Surveyed non-copyleft Rust RLNC and sliding-window FEC crates on crates.io (none wired into `benches/codec.rs` yet; no copyleft libraries included or referenced):

- `rlnc` `0.8.7` (`BSD-3-Clause`) — generation/block RLNC over GF(256).
- `rlnc-simdx` `1.3.1` (`Apache-2.0`) — `no_std` SIMD-accelerated RLNC over GF(2^8).
- `rlnc-cat-rs` `0.2.4` (`MIT OR Apache-2.0`) — RLNC over GF(2^8).
- `cu-fec` `1.4.0` (`Apache-2.0 AND BSD-3-Clause`) — `no_std` RFC 8681 sliding-window FEC.
- `zc-rlnc` `0.0.1` (`Apache-2.0`) — early-stage RLNC implementation.

## Unstable Cells

*(None; all 3-round interleaved paired medians agreed within `<1%` across rounds, and Criterion runs completed with narrow confidence intervals.)*

## Caveats & Measurement Details

- On Willow Cove (`Intel Core i5-1135G7`), legacy `fff 0.1.1` auto-selected `avx512`, matching `FFF_BACKEND=avx512` (~10x slower than `FFF_BACKEND=gfni`). Both are shown explicitly so the `fff` vs `fgf+gfm` comparison stays fair against working GFNI dispatch.
- `encoder_steady_state` (owned) copies payloads into both the circular slab and an `Arc<[u8]>` returned inside `SystematicPacket`; `push_source_raw` and `generate_repair_into` avoid that allocation and second copy.
- `recoder_recode` delegates row-coefficient accumulation to `gfm::incremental::RetainedRow::mul_coefficients_add` (dispatched row kernel per retained row) and payload combination to `fgf::ops::mul_into_gather`.
- Criterion ran with `sample-size = 15`, `warm-up-time = 1s`, `measurement-time = 2s` on Golden Cove and `sample-size = 12`, `warm-up-time = 1s`, `measurement-time = 1s` on Willow Cove.
