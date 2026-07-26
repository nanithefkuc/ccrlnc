use std::hint::black_box;
use std::time::{Duration, Instant};

use ccrlnc::{
    Config, Gf256, IncrementalDecoder, Recoder, SourceEncoder, SourcePacket, SystematicPacket,
    ValidatedConfig,
};

const SYSTEMATIC_COUNT: usize = 8_192;
const LOSS_STREAM_COUNT: usize = 2_048;
const ENCODER_SOURCE_COUNT: usize = 512;
const RECODE_COUNT: usize = 2_048;
const SAMPLE_COUNT: usize = 7;
const REPETITIONS: usize = 32;

fn main() {
    let config = Config::default().validate().unwrap();
    let systematic = make_systematic_packets(&config, SYSTEMATIC_COUNT);
    let loss_stream = make_loss_stream(&config, LOSS_STREAM_COUNT);
    let payload = payload(0, config.symbol_len());

    println!("benchmark,median_ns_per_item,items_per_second");
    run("decoder_systematic", SYSTEMATIC_COUNT, || {
        let mut decoder = IncrementalDecoder::new(config.clone());
        for packet in &systematic {
            black_box(decoder.push_systematic(packet).unwrap());
        }
    });
    run("decoder_10pct_loss", loss_stream.len(), || {
        let mut decoder = IncrementalDecoder::new(config.clone());
        for packet in &loss_stream {
            black_box(decoder.push_source_packet(packet).unwrap());
        }
    });
    run("encoder_steady_state", ENCODER_SOURCE_COUNT, || {
        let mut encoder = SourceEncoder::new(config.clone());
        for _ in 0..ENCODER_SOURCE_COUNT {
            black_box(encoder.push_source(black_box(&payload)).unwrap());
            if encoder.repair_due() {
                black_box(encoder.generate_repair().unwrap());
            }
        }
    });
    run("recoder_systematic", SYSTEMATIC_COUNT, || {
        let mut recoder = Recoder::new(config.clone());
        for packet in &systematic {
            black_box(recoder.push_systematic(packet).unwrap());
        }
    });
    run("recoder_10pct_loss", loss_stream.len(), || {
        let mut recoder = Recoder::new(config.clone());
        for packet in &loss_stream {
            black_box(recoder.push_source_packet(packet).unwrap());
        }
    });

    let mut saturated = Recoder::new(config.clone());
    for packet in &systematic[..config.recoding_window()] {
        saturated.push_systematic(packet).unwrap();
    }
    let weights = recode_weights(saturated.rank());
    run("recoder_recode", RECODE_COUNT, || {
        for _ in 0..RECODE_COUNT {
            black_box(saturated.recode(black_box(&weights)).unwrap());
        }
    });
}

fn run(name: &str, item_count: usize, mut operation: impl FnMut()) {
    operation();
    let mut samples = Vec::with_capacity(SAMPLE_COUNT);
    for _ in 0..SAMPLE_COUNT {
        let start = Instant::now();
        for _ in 0..REPETITIONS {
            operation();
        }
        samples.push(start.elapsed());
    }
    samples.sort_unstable();
    let median = samples[SAMPLE_COUNT / 2];
    print_result(name, item_count * REPETITIONS, median);
}

fn print_result(name: &str, item_count: usize, elapsed: Duration) {
    let seconds = elapsed.as_secs_f64();
    let ns_per_item = seconds * 1_000_000_000.0 / item_count as f64;
    let items_per_second = item_count as f64 / seconds;
    println!("{name},{ns_per_item:.2},{items_per_second:.2}");
}

fn make_systematic_packets(config: &ValidatedConfig, count: usize) -> Vec<SystematicPacket> {
    (0..count)
        .map(|source| {
            SystematicPacket::new(
                config,
                source as u64,
                payload(source as u64, config.symbol_len()),
            )
            .unwrap()
        })
        .collect()
}

fn make_loss_stream(config: &ValidatedConfig, count: usize) -> Vec<SourcePacket> {
    let mut encoder = SourceEncoder::new(config.clone());
    let mut packets = Vec::with_capacity(count + count / config.source_packets_per_repair());
    for source in 0..count {
        let systematic = encoder
            .push_source(&payload(source as u64, config.symbol_len()))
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

fn payload(source: u64, symbol_len: usize) -> Vec<u8> {
    (0..symbol_len)
        .map(|offset| {
            source
                .wrapping_mul(31)
                .wrapping_add((offset as u64).wrapping_mul(17)) as u8
        })
        .collect()
}

fn recode_weights(rank: usize) -> Vec<Gf256> {
    (0..rank)
        .map(|index| Gf256::from_byte((index as u8).wrapping_mul(37).wrapping_add(1)))
        .collect()
}
