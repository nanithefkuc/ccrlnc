//! End-to-end channel simulation tests using `wchannel`: IID erasures,
//! Gilbert-Elliott Markov bursts, packet reordering, and two-hop recoding,
//! cross-checked against `DenseDecoder`.

use ccrlnc::{
    CauchyAllocator, Config, DecodeError, DecoderEvent, DenseDecoder, Gf256, IncrementalDecoder,
    PacketEquation, Recoder, SourceEncoder, SourcePacket, ValidatedConfig,
};
use wchannel::InitialState;
use wchannel::packet::{
    DeliveryParams, DeliveryQueue, DuplicationMode, JitterDist, LossModel, PacketGeParams,
};
use wchannel::rng::Seed;

fn channel_config() -> ValidatedConfig {
    Config {
        encoding_window: 8,
        decoding_window: 24,
        source_packets_per_repair: 2,
        recoding_window: 12,
        symbol_len: 64,
        sequence_bits: 16,
        max_reordering: 12,
    }
    .validate()
    .unwrap()
}

fn source_payload(seq: u64, symbol_len: usize) -> Vec<u8> {
    (0..symbol_len)
        .map(|offset| {
            seq.wrapping_mul(37)
                .wrapping_add((offset as u64).wrapping_mul(13))
                .wrapping_add(seq.rotate_left(3)) as u8
        })
        .collect()
}

fn encode_stream(config: &ValidatedConfig, count: u64) -> (Vec<Vec<u8>>, Vec<SourcePacket>) {
    let mut encoder = SourceEncoder::new(config.clone());
    let mut sources = Vec::with_capacity(count as usize);
    let mut packets = Vec::with_capacity((count as usize) * 2);
    for seq in 0..count {
        let data = source_payload(seq, config.symbol_len());
        let sys = encoder.push_source(&data).unwrap();
        sources.push(data);
        packets.push(SourcePacket::Systematic(sys));
        if encoder.repair_due() {
            packets.push(SourcePacket::Repair(encoder.generate_repair().unwrap()));
        }
    }
    (sources, packets)
}

#[test]
fn iid_erasure_and_reordering_recovers_stream_and_matches_dense_oracle() {
    let config = channel_config();
    let cauchy = CauchyAllocator::new(&config);
    let (sources, packets) = encode_stream(&config, 16);

    let params = DeliveryParams {
        loss: LossModel::independent(0.20).unwrap(),
        initial: InitialState::Zero,
        base_delay: 5.0,
        jitter: 2.5,
        dist: JitterDist::Uniform,
        dup_prob: 0.10,
        dup_max_extra: 1,
        duplication: DuplicationMode::NetworkCopy,
    };
    let mut queue: DeliveryQueue<SourcePacket> =
        DeliveryQueue::new(Seed::new(0xCC21_11D0).stream(0), params).unwrap();
    for (idx, packet) in packets.into_iter().enumerate() {
        queue.submit(packet, idx as f64).unwrap();
    }

    let mut decoder = IncrementalDecoder::new(config.clone());
    let mut equations: Vec<PacketEquation> = Vec::new();
    let mut recovered = Vec::new();
    let mut lost = Vec::new();
    queue
        .drain_all(|arrival| {
            let eq = arrival.payload.equation(&config, &cauchy).unwrap();
            equations.push(eq);
            let update = decoder.push_source_packet(&arrival.payload).unwrap();
            for event in update.events {
                match event {
                    DecoderEvent::Decoded {
                        source_sequence,
                        payload,
                    } => recovered.push((source_sequence, payload)),
                    DecoderEvent::Lost { source_sequence } => lost.push(source_sequence),
                    DecoderEvent::LostRange {
                        first_source,
                        end_source,
                    } => lost.extend(first_source..end_source),
                }
            }
        })
        .unwrap();

    // Flush remaining decisions against the dense oracle for [0, 16).
    let dense = DenseDecoder::decode(&config, 0, 16, &equations);
    match dense {
        Ok(expected) => {
            assert!(lost.is_empty(), "unexpected lost symbols: {lost:?}");
            recovered.sort_by_key(|(seq, _)| *seq);
            assert_eq!(recovered.len(), expected.len());
            for (idx, (seq, data)) in recovered.iter().enumerate() {
                assert_eq!(*seq, idx as u64);
                assert_eq!(data, &sources[idx]);
                assert_eq!(data, &expected[idx]);
            }
        }
        Err(DecodeError::InsufficientRank { rank, required: 16 }) => {
            assert_eq!(decoder.rank(), rank);
            for (seq, data) in &recovered {
                assert_eq!(data, &sources[*seq as usize]);
            }
        }
        Err(other) => panic!("unexpected dense oracle error: {other:?}"),
    }
}

#[test]
fn gilbert_elliott_burst_channel_matches_dense_oracle_on_every_recovered_symbol() {
    let config = channel_config();
    let cauchy = CauchyAllocator::new(&config);
    let (sources, packets) = encode_stream(&config, 20);

    let params = DeliveryParams {
        loss: LossModel::gilbert_elliott(PacketGeParams {
            pi_bad: 0.15,
            mean_bad_len: 3.0,
            loss_good: 0.02,
            loss_bad: 0.70,
        })
        .unwrap(),
        initial: InitialState::Zero,
        base_delay: 8.0,
        jitter: 4.0,
        dist: JitterDist::Uniform,
        dup_prob: 0.05,
        dup_max_extra: 1,
        duplication: DuplicationMode::NetworkCopy,
    };
    let mut queue: DeliveryQueue<SourcePacket> =
        DeliveryQueue::new(Seed::new(0xCC21_6E01).stream(1), params).unwrap();
    for (idx, packet) in packets.into_iter().enumerate() {
        queue.submit(packet, idx as f64).unwrap();
    }

    let mut decoder = IncrementalDecoder::new(config.clone());
    let mut equations = Vec::new();
    let mut recovered = Vec::new();
    queue
        .drain_all(|arrival| {
            let eq = arrival.payload.equation(&config, &cauchy).unwrap();
            equations.push(eq);
            let update = decoder.push_source_packet(&arrival.payload).unwrap();
            for event in update.events {
                if let DecoderEvent::Decoded {
                    source_sequence,
                    payload,
                } = event
                {
                    recovered.push((source_sequence, payload));
                }
            }
        })
        .unwrap();

    for (seq, data) in &recovered {
        assert_eq!(data, &sources[*seq as usize]);
    }

    // Cross-check against DenseDecoder over [0, 20).
    let dense = DenseDecoder::decode(&config, 0, 20, &equations);
    match dense {
        Ok(expected) => {
            assert_eq!(decoder.rank(), 20);
            assert_eq!(expected, sources);
        }
        Err(DecodeError::InsufficientRank { rank, required: 20 }) => {
            assert_eq!(decoder.rank(), rank);
        }
        Err(other) => panic!("unexpected dense oracle error: {other:?}"),
    }
}

#[test]
fn two_hop_recoding_over_lossy_reordered_wchannel_links_recovers_block() {
    let config = Config {
        encoding_window: 8,
        decoding_window: 16,
        source_packets_per_repair: 1,
        recoding_window: 12,
        symbol_len: 48,
        sequence_bits: 16,
        max_reordering: 8,
    }
    .validate()
    .unwrap();
    let cauchy = CauchyAllocator::new(&config);
    let (sources, source_packets) = encode_stream(&config, 8);

    // Hop 1: source -> intermediate recoder with erasures and reordering.
    let hop1_params = DeliveryParams {
        loss: LossModel::independent(0.15).unwrap(),
        initial: InitialState::Zero,
        base_delay: 2.0,
        jitter: 1.5,
        dist: JitterDist::Uniform,
        dup_prob: 0.0,
        dup_max_extra: 0,
        duplication: DuplicationMode::NetworkCopy,
    };
    let mut link1: DeliveryQueue<SourcePacket> =
        DeliveryQueue::new(Seed::new(0xCC21_2001).stream(0), hop1_params).unwrap();
    for (idx, packet) in source_packets.into_iter().enumerate() {
        link1.submit(packet, idx as f64).unwrap();
    }

    let mut hop1 = Recoder::new(config.clone());
    let mut hop1_emitted = Vec::new();
    let mut recode_seq = 0usize;
    link1
        .drain_all(|arrival| {
            hop1.push_source_packet(&arrival.payload).unwrap();
            if hop1.rank() > 0 {
                let weights: Vec<Gf256> = (0..hop1.rank())
                    .map(|idx| {
                        let raw = ((recode_seq * 19 + idx * 41) % 255 + 1) as u8;
                        Gf256::from_raw(raw)
                    })
                    .collect();
                hop1_emitted.push(hop1.recode(&weights).unwrap());
                recode_seq += 1;
            }
        })
        .unwrap();

    // Hop 2: intermediate recoder 1 -> intermediate recoder 2 -> receiver.
    let mut hop2 = Recoder::new(config.clone());
    let mut hop2_emitted = Vec::new();
    for (idx, pkt) in hop1_emitted.iter().enumerate() {
        hop2.push_recoded(pkt).unwrap();
        if hop2.rank() > 0 {
            let weights: Vec<Gf256> = (0..hop2.rank())
                .map(|j| {
                    let raw = ((idx * 29 + j * 53) % 255 + 1) as u8;
                    Gf256::from_raw(raw)
                })
                .collect();
            hop2_emitted.push(hop2.recode(&weights).unwrap());
        }
    }

    let mut receiver = IncrementalDecoder::new(config.clone());
    let mut rx_equations = Vec::new();
    let mut decoded = Vec::new();
    for pkt in &hop2_emitted {
        rx_equations.push(pkt.equation().clone());
        let update = receiver.push_recoded(pkt).unwrap();
        for event in update.events {
            if let DecoderEvent::Decoded {
                source_sequence,
                payload,
            } = event
            {
                decoded.push((source_sequence, payload));
            }
        }
    }

    // Verify consistency against DenseDecoder (and full recovery when hop1 had full rank).
    let dense = DenseDecoder::decode(&config, 0, 8, &rx_equations);
    match dense {
        Ok(expected) => {
            assert_eq!(expected, sources);
            decoded.sort_by_key(|(seq, _)| *seq);
            assert_eq!(
                decoded.into_iter().map(|(_, p)| p).collect::<Vec<_>>(),
                sources
            );
        }
        Err(DecodeError::InsufficientRank { rank, required: 8 }) => {
            assert_eq!(receiver.rank(), rank);
            assert_eq!(hop1.rank(), rank);
            for (seq, data) in &decoded {
                assert_eq!(data, &sources[*seq as usize]);
            }
        }
        Err(other) => panic!("unexpected dense oracle error: {other:?}"),
    }
    let _ = cauchy;
}
