use ccrlnc::{
    BasisError, Config, DecoderError, DecoderEvent, Gf256, IncrementalDecoder, Innovation,
    PacketEquation, PacketError, RecodeError, RecodedPacket, Recoder, SourceEncoder,
    SystematicPacket, ValidatedConfig,
};

fn test_config() -> ValidatedConfig {
    Config {
        encoding_window: 4,
        decoding_window: 8,
        source_packets_per_repair: 2,
        recoding_window: 4,
        symbol_len: 16,
        sequence_bits: 8,
        max_reordering: 8,
    }
    .validate()
    .unwrap()
}

fn payload(source: u8, symbol_len: usize) -> Vec<u8> {
    (0..symbol_len)
        .map(|offset| source.wrapping_mul(43).wrapping_add(offset as u8))
        .collect()
}

fn encoded_sources(config: &ValidatedConfig) -> Vec<SystematicPacket> {
    let mut encoder = SourceEncoder::new(config.clone());
    let mut sources = Vec::new();
    for source in 0..4 {
        sources.push(
            encoder
                .push_source(&payload(source, config.symbol_len()))
                .unwrap(),
        );
        if encoder.repair_due() {
            encoder.generate_repair().unwrap();
        }
    }
    sources
}

fn field_values(values: &[u8]) -> Vec<Gf256> {
    values.iter().copied().map(Gf256::from_byte).collect()
}

fn decoded_events(updates: impl IntoIterator<Item = Vec<DecoderEvent>>) -> Vec<(u64, Vec<u8>)> {
    updates
        .into_iter()
        .flatten()
        .filter_map(|event| match event {
            DecoderEvent::Decoded {
                source_sequence,
                payload,
            } => Some((source_sequence, payload)),
            DecoderEvent::Lost { .. } | DecoderEvent::LostRange { .. } => None,
        })
        .collect()
}

#[test]
fn recoder_combines_normalized_rows_and_trims_zero_boundaries() {
    let config = test_config();
    let sources = encoded_sources(&config);
    let mut recoder = Recoder::new(config.clone());
    for source in &sources {
        recoder.push_systematic(source).unwrap();
    }
    assert_eq!(recoder.rank(), 4);

    let weights = field_values(&[1, 2, 3, 4]);
    let packet = recoder.recode(&weights).unwrap();
    assert_eq!(packet.equation().first_source(), 0);
    assert_eq!(packet.equation().coefficients(), weights);
    let mut expected = vec![0; config.symbol_len()];
    for (source, &weight) in sources.iter().zip(&weights) {
        for (output, &value) in expected.iter_mut().zip(source.payload()) {
            *output ^= weight.mul(Gf256::from_byte(value)).to_byte();
        }
    }
    assert_eq!(packet.equation().payload(), expected);

    let trimmed = recoder.recode(&field_values(&[0, 5, 0, 0])).unwrap();
    assert_eq!(trimmed.equation().first_source(), 1);
    assert_eq!(trimmed.equation().coefficients(), &[Gf256::from_byte(5)]);
}

#[test]
fn recoder_rejects_invalid_mixing_weights() {
    let config = test_config();
    let sources = encoded_sources(&config);
    let mut recoder = Recoder::new(config);
    recoder.push_systematic(&sources[0]).unwrap();
    assert_eq!(
        recoder.recode(&[]),
        Err(RecodeError::WrongCoefficientCount {
            expected: 1,
            actual: 0,
        })
    );
    assert_eq!(
        recoder.recode(&[Gf256::ZERO]),
        Err(RecodeError::ZeroCombination)
    );
}

#[test]
fn recoding_non_unit_repair_rows_preserves_the_source_equation() {
    let config = test_config();
    let mut encoder = SourceEncoder::new(config.clone());
    let mut sources = Vec::new();
    let mut repairs = Vec::new();
    for source in 0..4 {
        sources.push(
            encoder
                .push_source(&payload(source, config.symbol_len()))
                .unwrap(),
        );
        if encoder.repair_due() {
            repairs.push(encoder.generate_repair().unwrap());
        }
    }
    let mut recoder = Recoder::new(config.clone());
    for repair in &repairs {
        recoder.push_repair(repair).unwrap();
    }
    assert_eq!(recoder.rank(), 2);
    let recoded = recoder.recode(&field_values(&[5, 7])).unwrap();

    let mut expected = vec![0; config.symbol_len()];
    for (offset, &coefficient) in recoded.equation().coefficients().iter().enumerate() {
        let source = &sources[recoded.equation().first_source() as usize + offset];
        for (output, &value) in expected.iter_mut().zip(source.payload()) {
            *output ^= coefficient.mul(Gf256::from_byte(value)).to_byte();
        }
    }
    assert_eq!(recoded.equation().payload(), expected);
}

#[test]
fn recoder_tracks_dependency_inconsistency_and_window_eviction() {
    let config = Config {
        encoding_window: 2,
        decoding_window: 4,
        source_packets_per_repair: 1,
        recoding_window: 2,
        symbol_len: 4,
        sequence_bits: 8,
        max_reordering: 2,
    }
    .validate()
    .unwrap();
    let source_zero = SystematicPacket::new(&config, 0, vec![1; 4]).unwrap();
    let source_two = SystematicPacket::new(&config, 2, vec![2; 4]).unwrap();
    let mut recoder = Recoder::new(config.clone());

    assert!(matches!(
        recoder.push_systematic(&source_zero).unwrap().innovation,
        Innovation::Innovative { pivot_source: 0 }
    ));
    assert_eq!(
        recoder.push_systematic(&source_zero).unwrap().innovation,
        Innovation::Dependent
    );
    let conflicting = SystematicPacket::new(&config, 0, vec![9; 4]).unwrap();
    assert_eq!(
        recoder.push_systematic(&conflicting).unwrap().innovation,
        Innovation::Inconsistent
    );

    let shifted = recoder.push_systematic(&source_two).unwrap();
    assert_eq!(shifted.evicted, 1);
    assert_eq!(shifted.rank, 1);
    assert_eq!(recoder.window_start(), 1);
    assert_eq!(
        recoder.push_systematic(&source_zero),
        Err(RecodeError::Basis(BasisError::NonzeroOutsideWindow {
            source_sequence: 0,
        }))
    );
}

#[test]
fn two_multicast_receivers_decode_different_loss_patterns() {
    let config = test_config();
    let sources = encoded_sources(&config);
    let mut recoder = Recoder::new(config.clone());
    for source in &sources {
        recoder.push_systematic(source).unwrap();
    }
    let first = recoder.recode(&field_values(&[1, 1, 1, 1])).unwrap();
    let second = recoder.recode(&field_values(&[1, 2, 3, 4])).unwrap();

    let mut receiver_a = IncrementalDecoder::new(config.clone());
    let updates_a = vec![
        receiver_a.push_systematic(&sources[2]).unwrap().events,
        receiver_a.push_systematic(&sources[3]).unwrap().events,
        receiver_a.push_recoded(&first).unwrap().events,
        receiver_a.push_recoded(&second).unwrap().events,
    ];
    let mut receiver_b = IncrementalDecoder::new(config);
    let updates_b = vec![
        receiver_b.push_systematic(&sources[0]).unwrap().events,
        receiver_b.push_systematic(&sources[1]).unwrap().events,
        receiver_b.push_recoded(&first).unwrap().events,
        receiver_b.push_recoded(&second).unwrap().events,
    ];
    let expected: Vec<_> = sources
        .iter()
        .map(|source| (source.source_sequence(), source.payload().to_vec()))
        .collect();
    assert_eq!(decoded_events(updates_a), expected);
    assert_eq!(decoded_events(updates_b), expected);
}

#[test]
fn recoded_packets_remain_decodable_across_two_intermediate_hops() {
    let config = test_config();
    let sources = encoded_sources(&config);
    let mut first_hop = Recoder::new(config.clone());
    for source in &sources {
        first_hop.push_systematic(source).unwrap();
    }
    let first = first_hop.recode(&field_values(&[1, 1, 1, 1])).unwrap();
    let second = first_hop.recode(&field_values(&[1, 2, 3, 4])).unwrap();

    let mut second_hop = Recoder::new(config.clone());
    second_hop.push_recoded(&first).unwrap();
    second_hop.push_recoded(&second).unwrap();
    assert_eq!(second_hop.rank(), 2);
    let mixed_first = second_hop.recode(&field_values(&[1, 1])).unwrap();
    let mixed_second = second_hop.recode(&field_values(&[1, 2])).unwrap();
    assert!(mixed_first.equation().coefficients().len() <= config.recoding_window());
    assert!(mixed_second.equation().coefficients().len() <= config.recoding_window());

    let mut receiver = IncrementalDecoder::new(config);
    let updates = vec![
        receiver.push_systematic(&sources[2]).unwrap().events,
        receiver.push_systematic(&sources[3]).unwrap().events,
        receiver.push_recoded(&mixed_first).unwrap().events,
        receiver.push_recoded(&mixed_second).unwrap().events,
    ];
    let expected: Vec<_> = sources
        .iter()
        .map(|source| (source.source_sequence(), source.payload().to_vec()))
        .collect();
    assert_eq!(decoded_events(updates), expected);
}

#[test]
fn explicit_recoded_packet_round_trips_its_equation() {
    let config = test_config();
    let packet = RecodedPacket::new(
        &config,
        5,
        field_values(&[7, 0, 9]),
        vec![11; config.symbol_len()],
    )
    .unwrap();
    let equation = packet.clone().into_equation();
    assert_eq!(packet.equation(), &equation);
}

#[test]
fn source_repairs_and_recoded_packets_reject_cross_context_use() {
    let source_config = test_config();
    let receiving_config = Config {
        encoding_window: 2,
        decoding_window: 8,
        source_packets_per_repair: 2,
        recoding_window: 2,
        symbol_len: 16,
        sequence_bits: 8,
        max_reordering: 8,
    }
    .validate()
    .unwrap();
    let mut encoder = SourceEncoder::new(source_config.clone());
    encoder
        .push_source(&payload(0, source_config.symbol_len()))
        .unwrap();
    encoder
        .push_source(&payload(1, source_config.symbol_len()))
        .unwrap();
    let repair = encoder.generate_repair().unwrap();
    let overwide = RecodedPacket::new(
        &source_config,
        0,
        field_values(&[1, 2, 3, 4]),
        vec![7; source_config.symbol_len()],
    )
    .unwrap();
    let expected = PacketError::ContextMismatch {
        expected: receiving_config.context(),
        actual: source_config.context(),
    };

    let mut decoder = IncrementalDecoder::new(receiving_config.clone());
    assert_eq!(
        decoder.push_repair(&repair),
        Err(DecoderError::Packet(expected.clone()))
    );
    assert_eq!(
        decoder.push_recoded(&overwide),
        Err(DecoderError::Packet(expected.clone()))
    );
    assert_eq!(decoder.latest_endpoint(), None);
    assert_eq!(decoder.rank(), 0);

    let mut recoder = Recoder::new(receiving_config);
    assert_eq!(
        recoder.push_repair(&repair),
        Err(RecodeError::Packet(expected.clone()))
    );
    assert_eq!(
        recoder.push_recoded(&overwide),
        Err(RecodeError::Packet(expected))
    );
    assert_eq!(recoder.latest_endpoint(), None);
    assert_eq!(recoder.rank(), 0);
}

#[test]
fn recoder_handles_the_final_u64_coordinate() {
    let config = Config {
        encoding_window: 1,
        decoding_window: 1,
        source_packets_per_repair: 1,
        recoding_window: 1,
        symbol_len: 1,
        sequence_bits: 2,
        max_reordering: 0,
    }
    .validate()
    .unwrap();
    let source = SystematicPacket::new(&config, u64::MAX, vec![42]).unwrap();
    let mut recoder = Recoder::new(config);
    recoder.push_systematic(&source).unwrap();
    let packet = recoder.recode(&[Gf256::from_byte(7)]).unwrap();
    assert_eq!(packet.equation().first_source(), u64::MAX);
    assert_eq!(packet.equation().coefficients(), &[Gf256::from_byte(7)]);
    assert_eq!(
        packet.equation().payload(),
        &[Gf256::from_byte(7).mul(Gf256::from_byte(42)).to_byte()]
    );
}

#[test]
fn window_advance_evicts_only_rows_pivoted_on_expired_coordinates() {
    let config = test_config();
    let sources: Vec<_> = (0u8..6)
        .map(|source| {
            SystematicPacket::new(
                &config,
                u64::from(source),
                payload(source, config.symbol_len()),
            )
            .unwrap()
        })
        .collect();
    let mut recoder = Recoder::new(config);

    recoder.push_systematic(&sources[0]).unwrap();
    recoder.push_systematic(&sources[2]).unwrap();
    assert_eq!(recoder.window_start(), 0);
    assert_eq!(recoder.pivots().collect::<Vec<_>>(), vec![0, 2]);

    // Source 4 ends the window at [1, 4], expiring only the row pivoted on 0.
    let shifted = recoder.push_systematic(&sources[4]).unwrap();
    assert_eq!(shifted.evicted, 1);
    assert_eq!(shifted.rank, 2);
    assert_eq!(recoder.window_start(), 1);
    assert_eq!(recoder.window_end(), 4);
    assert_eq!(recoder.pivots().collect::<Vec<_>>(), vec![2, 4]);

    let shifted = recoder.push_systematic(&sources[5]).unwrap();
    assert_eq!(shifted.evicted, 0);
    assert_eq!(recoder.pivots().collect::<Vec<_>>(), vec![2, 4, 5]);
}

#[test]
fn coupled_rows_stay_recodable_across_a_window_shift() {
    let config = test_config();
    let symbols: Vec<_> = (0u8..5)
        .map(|source| payload(source, config.symbol_len()))
        .collect();
    let xor = |left: &[u8], right: &[u8]| -> Vec<u8> {
        left.iter().zip(right).map(|(a, b)| a ^ b).collect()
    };
    let zero_plus_two = PacketEquation::new(
        &config,
        0,
        field_values(&[1, 0, 1]),
        xor(&symbols[0], &symbols[2]),
    )
    .unwrap();
    let two_plus_three = PacketEquation::new(
        &config,
        2,
        field_values(&[1, 1]),
        xor(&symbols[2], &symbols[3]),
    )
    .unwrap();
    let systematic_four = SystematicPacket::new(&config, 4, symbols[4].clone()).unwrap();

    let mut recoder = Recoder::new(config.clone());
    recoder.push_equation(&zero_plus_two).unwrap();
    recoder.push_equation(&two_plus_three).unwrap();
    assert_eq!(recoder.pivots().collect::<Vec<_>>(), vec![0, 2]);

    // The window becomes [1, 4] and drops the row pivoted on the expired 0.
    // The row pivoted on 2 references no expired coordinate and survives.
    let shifted = recoder.push_systematic(&systematic_four).unwrap();
    assert_eq!(shifted.evicted, 1);
    assert_eq!(recoder.pivots().collect::<Vec<_>>(), vec![2, 4]);

    let recoded = recoder.recode(&field_values(&[1, 1])).unwrap();
    assert_eq!(recoded.equation().first_source(), 2);
    assert_eq!(recoded.equation().coefficients(), field_values(&[1, 1, 1]));
    assert_eq!(
        recoded.equation().payload(),
        xor(&xor(&symbols[2], &symbols[3]), &symbols[4])
    );
}
