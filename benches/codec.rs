//! Criterion benchmarks for owned and zero-allocation steady-state CCRLNC
//! encoding, incremental decoding, and intermediate-node recoding.
//!
//! Records land in `BENCHMARKS.md`.

use std::hint::black_box;

use ccrlnc::{
    Config, DecoderEventRef, Gf256, IncrementalDecoder, Recoder, SourceEncoder, SourcePacket,
    SystematicPacket, ValidatedConfig,
};
use criterion::{Criterion, Throughput, criterion_group, criterion_main};

const SYSTEMATIC_COUNT: usize = 4_096;
const LOSS_STREAM_COUNT: usize = 1_024;
const ENCODER_SOURCE_COUNT: usize = 512;
const RECODE_COUNT: usize = 1_024;

fn make_payload(source: u64, symbol_len: usize) -> Vec<u8> {
    (0..symbol_len)
        .map(|offset| {
            source
                .wrapping_mul(31)
                .wrapping_add((offset as u64).wrapping_mul(17)) as u8
        })
        .collect()
}

fn make_systematic_packets(config: &ValidatedConfig, count: usize) -> Vec<SystematicPacket> {
    (0..count)
        .map(|source| {
            SystematicPacket::new(
                config,
                source as u64,
                make_payload(source as u64, config.symbol_len()),
            )
            .unwrap()
        })
        .collect()
}

fn make_raw_sources(config: &ValidatedConfig, count: usize) -> Vec<Vec<u8>> {
    (0..count)
        .map(|source| make_payload(source as u64, config.symbol_len()))
        .collect()
}

fn make_loss_stream(config: &ValidatedConfig, count: usize) -> Vec<SourcePacket> {
    let mut encoder = SourceEncoder::new(config.clone());
    let mut packets = Vec::with_capacity(count + count / config.source_packets_per_repair());
    for source in 0..count {
        let systematic = encoder
            .push_source(&make_payload(source as u64, config.symbol_len()))
            .unwrap();
        if source % 10 != 3 {
            packets.push(SourcePacket::Systematic(systematic));
        }
        if encoder.repair_due() {
            packets.push(SourcePacket::Repair(encoder.generate_repair().unwrap()));
        }
    }
    packets
}

fn make_raw_loss_stream(config: &ValidatedConfig, count: usize) -> Vec<(bool, u64, Vec<u8>)> {
    let mut encoder = SourceEncoder::new(config.clone());
    let mut packets = Vec::with_capacity(count + count / config.source_packets_per_repair());
    let mut repair = vec![0u8; config.symbol_len()];
    for source in 0..count {
        let data = make_payload(source as u64, config.symbol_len());
        let seq = encoder.push_source_raw(&data).unwrap();
        if source % 10 != 3 {
            packets.push((true, seq, data));
        }
        if encoder.repair_due() {
            let endpoint = encoder.generate_repair_into(&mut repair).unwrap();
            packets.push((false, endpoint, repair.clone()));
        }
    }
    packets
}

fn recode_weights(rank: usize) -> Vec<Gf256> {
    (0..rank)
        .map(|index| Gf256::from_raw((index as u8).wrapping_mul(37).wrapping_add(1)))
        .collect()
}

fn codec_benchmarks(c: &mut Criterion) {
    let config = Config::default().validate().unwrap();
    let sym_len = config.symbol_len();
    let systematic = make_systematic_packets(&config, SYSTEMATIC_COUNT);
    let raw_sources = make_raw_sources(&config, SYSTEMATIC_COUNT);
    let loss_stream = make_loss_stream(&config, LOSS_STREAM_COUNT);
    let raw_loss_stream = make_raw_loss_stream(&config, LOSS_STREAM_COUNT);
    let payload = make_payload(0, sym_len);

    // Pre-built saturated recoder for recode/recode_into.
    let mut saturated = Recoder::new(config.clone());
    for packet in &systematic[..config.recoding_window()] {
        saturated.push_systematic(packet).unwrap();
    }
    let weights = recode_weights(saturated.rank());

    // Decoder benchmarks (owned and zero-alloc raw).
    let mut dec = c.benchmark_group("decoder");
    dec.throughput(Throughput::Elements(SYSTEMATIC_COUNT as u64));
    dec.bench_function("systematic_owned", |b| {
        b.iter(|| {
            let mut decoder = IncrementalDecoder::new(config.clone());
            for packet in &systematic {
                black_box(decoder.push_systematic(black_box(packet)).unwrap());
            }
        });
    });
    dec.bench_function("systematic_raw", |b| {
        b.iter(|| {
            let mut decoder = IncrementalDecoder::new(config.clone());
            let mut delivered = 0usize;
            for (seq, data) in raw_sources.iter().enumerate() {
                decoder
                    .push_systematic_raw_with(seq as u64, black_box(data), |ev| {
                        if let DecoderEventRef::Decoded { payload, .. } = ev {
                            black_box(payload);
                            delivered += 1;
                        }
                    })
                    .unwrap();
            }
            black_box(delivered)
        });
    });

    dec.throughput(Throughput::Elements(loss_stream.len() as u64));
    dec.bench_function("loss_10pct_owned", |b| {
        b.iter(|| {
            let mut decoder = IncrementalDecoder::new(config.clone());
            for packet in &loss_stream {
                black_box(decoder.push_source_packet(black_box(packet)).unwrap());
            }
        });
    });
    dec.bench_function("loss_10pct_raw", |b| {
        b.iter(|| {
            let mut decoder = IncrementalDecoder::new(config.clone());
            let mut delivered = 0usize;
            for (is_sys, seq, data) in &raw_loss_stream {
                if *is_sys {
                    decoder
                        .push_systematic_raw_with(*seq, black_box(data), |ev| {
                            if let DecoderEventRef::Decoded { payload, .. } = ev {
                                black_box(payload);
                                delivered += 1;
                            }
                        })
                        .unwrap();
                } else {
                    decoder
                        .push_repair_raw_with(*seq, black_box(data), |ev| {
                            if let DecoderEventRef::Decoded { payload, .. } = ev {
                                black_box(payload);
                                delivered += 1;
                            }
                        })
                        .unwrap();
                }
            }
            black_box(delivered)
        });
    });
    dec.finish();

    // Encoder benchmarks (owned and zero-alloc raw).
    let mut enc = c.benchmark_group("encoder");
    enc.throughput(Throughput::Elements(ENCODER_SOURCE_COUNT as u64));
    enc.bench_function("steady_state_owned", |b| {
        b.iter(|| {
            let mut encoder = SourceEncoder::new(config.clone());
            for _ in 0..ENCODER_SOURCE_COUNT {
                black_box(encoder.push_source(black_box(&payload)).unwrap());
                if encoder.repair_due() {
                    black_box(encoder.generate_repair().unwrap());
                }
            }
        });
    });
    enc.bench_function("steady_state_raw", |b| {
        let mut repair_out = vec![0u8; sym_len];
        b.iter(|| {
            let mut encoder = SourceEncoder::new(config.clone());
            for _ in 0..ENCODER_SOURCE_COUNT {
                black_box(encoder.push_source_raw(black_box(&payload)).unwrap());
                if encoder.repair_due() {
                    black_box(encoder.generate_repair_into(&mut repair_out).unwrap());
                    black_box(&repair_out);
                }
            }
        });
    });
    enc.finish();

    // Recoder benchmarks (owned and zero-alloc raw).
    let mut rec = c.benchmark_group("recoder");
    rec.throughput(Throughput::Elements(SYSTEMATIC_COUNT as u64));
    rec.bench_function("systematic_owned", |b| {
        b.iter(|| {
            let mut recoder = Recoder::new(config.clone());
            for packet in &systematic {
                black_box(recoder.push_systematic(black_box(packet)).unwrap());
            }
        });
    });
    rec.bench_function("systematic_raw", |b| {
        b.iter(|| {
            let mut recoder = Recoder::new(config.clone());
            for (seq, data) in raw_sources.iter().enumerate() {
                black_box(
                    recoder
                        .push_systematic_raw(seq as u64, black_box(data))
                        .unwrap(),
                );
            }
        });
    });

    rec.throughput(Throughput::Elements(loss_stream.len() as u64));
    rec.bench_function("loss_10pct_owned", |b| {
        b.iter(|| {
            let mut recoder = Recoder::new(config.clone());
            for packet in &loss_stream {
                black_box(recoder.push_source_packet(black_box(packet)).unwrap());
            }
        });
    });
    rec.bench_function("loss_10pct_raw", |b| {
        b.iter(|| {
            let mut recoder = Recoder::new(config.clone());
            for (is_sys, seq, data) in &raw_loss_stream {
                if *is_sys {
                    black_box(recoder.push_systematic_raw(*seq, black_box(data)).unwrap());
                } else {
                    black_box(recoder.push_repair_raw(*seq, black_box(data)).unwrap());
                }
            }
        });
    });

    rec.throughput(Throughput::Elements(RECODE_COUNT as u64));
    rec.bench_function("recode_owned", |b| {
        b.iter(|| {
            for _ in 0..RECODE_COUNT {
                black_box(saturated.recode(black_box(&weights)).unwrap());
            }
        });
    });
    rec.bench_function("recode_into", |b| {
        let mut coeffs_out = Vec::with_capacity(config.recoding_window());
        let mut payload_out = vec![0u8; sym_len];
        b.iter(|| {
            for _ in 0..RECODE_COUNT {
                black_box(
                    saturated
                        .recode_into(black_box(&weights), &mut coeffs_out, &mut payload_out)
                        .unwrap(),
                );
                black_box(&coeffs_out);
                black_box(&payload_out);
            }
        });
    });
    rec.finish();
}

criterion_group!(benches, codec_benchmarks);
criterion_main!(benches);
