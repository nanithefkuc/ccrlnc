use ccrlnc::{
    CauchyAllocator, Config, DecodeError, DenseDecoder, EncodeError, Gf256, PacketEquation,
    SourceEncoder, SourceRepairPacket, SystematicPacket, ValidatedConfig,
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

fn source_payload(source: u8, symbol_len: usize) -> Vec<u8> {
    (0..symbol_len)
        .map(|offset| source.wrapping_mul(31).wrapping_add(offset as u8))
        .collect()
}

fn encode_sources(
    count: usize,
) -> (
    ValidatedConfig,
    Vec<SystematicPacket>,
    Vec<SourceRepairPacket>,
) {
    let config = test_config();
    let mut encoder = SourceEncoder::new(config.clone());
    let mut systematic = Vec::new();
    let mut repairs = Vec::new();
    for source in 0..count {
        systematic.push(
            encoder
                .push_source(&source_payload(source as u8, config.symbol_len()))
                .unwrap(),
        );
        if encoder.repair_due() {
            repairs.push(encoder.generate_repair().unwrap());
        }
    }
    (config, systematic, repairs)
}

#[test]
fn encoder_enforces_schedule_and_bounded_window() {
    let config = test_config();
    let mut encoder = SourceEncoder::new(config.clone());

    assert_eq!(encoder.generate_repair(), Err(EncodeError::RepairNotDue));
    encoder
        .push_source(&source_payload(0, config.symbol_len()))
        .unwrap();
    encoder
        .push_source(&source_payload(1, config.symbol_len()))
        .unwrap();
    assert!(encoder.repair_due());
    assert_eq!(
        encoder.push_source(&source_payload(2, config.symbol_len())),
        Err(EncodeError::RepairPending { endpoint: 1 })
    );

    let first_repair = encoder.generate_repair().unwrap();
    assert_eq!(first_repair.endpoint(), 1);
    assert_eq!(first_repair.span(), 2);
    assert_eq!(first_repair.first_source(), 0);

    for source in 2..6 {
        encoder
            .push_source(&source_payload(source, config.symbol_len()))
            .unwrap();
        if encoder.repair_due() {
            encoder.generate_repair().unwrap();
        }
    }
    assert_eq!(encoder.retained_sources(), config.encoding_window());
    assert_eq!(encoder.next_source_sequence(), 6);
}

#[test]
fn implicit_repair_vector_and_payload_match_direct_sum() {
    let (config, systematic, repairs) = encode_sources(4);
    let cauchy = CauchyAllocator::new(&config);
    let repair = &repairs[1];
    assert_eq!(repair.endpoint(), 3);
    assert_eq!(repair.repair_serial(), Ok(1));

    let coefficients = repair.coefficients(&config, &cauchy).unwrap();
    assert_eq!(coefficients.len(), 4);
    for (source, &coefficient) in coefficients.iter().enumerate() {
        assert_eq!(coefficient, cauchy.coefficient(source as u64, 1));
    }

    let mut expected = vec![0; config.symbol_len()];
    for (packet, &coefficient) in systematic.iter().zip(&coefficients) {
        for (output, &source) in expected.iter_mut().zip(packet.payload()) {
            *output ^= coefficient.mul(Gf256::from_byte(source)).to_byte();
        }
    }
    assert_eq!(repair.payload(), expected);

    let equation = repair.equation(&config, &cauchy).unwrap();
    assert_eq!(equation.first_source(), 0);
    assert_eq!(equation.coefficients(), coefficients);
    assert_eq!(equation.payload(), expected);
}

#[test]
fn steady_state_repair_excludes_expired_sources() {
    let (config, systematic, repairs) = encode_sources(6);
    let cauchy = CauchyAllocator::new(&config);
    let repair = &repairs[2];
    assert_eq!(repair.endpoint(), 5);
    assert_eq!(repair.first_source(), 2);
    assert_eq!(repair.span(), 4);

    let coefficients = repair.coefficients(&config, &cauchy).unwrap();
    let mut expected = vec![0; config.symbol_len()];
    for (packet, &coefficient) in systematic[2..].iter().zip(&coefficients) {
        for (output, &source) in expected.iter_mut().zip(packet.payload()) {
            *output ^= coefficient.mul(Gf256::from_byte(source)).to_byte();
        }
    }
    assert_eq!(repair.payload(), expected);
}

#[test]
fn dense_oracle_decodes_systematic_round_trip() {
    let (config, systematic, _) = encode_sources(4);
    let equations: Vec<_> = systematic
        .iter()
        .map(|packet| packet.equation(&config).unwrap())
        .collect();
    let decoded = DenseDecoder::decode(&config, 0, 4, &equations).unwrap();
    let expected: Vec<_> = systematic
        .iter()
        .map(|packet| packet.payload().to_vec())
        .collect();
    assert_eq!(decoded, expected);
}

#[test]
fn dense_oracle_recovers_two_erased_sources() {
    let (config, systematic, repairs) = encode_sources(4);
    let cauchy = CauchyAllocator::new(&config);
    let equations = vec![
        systematic[1].equation(&config).unwrap(),
        systematic[3].equation(&config).unwrap(),
        repairs[0].equation(&config, &cauchy).unwrap(),
        repairs[1].equation(&config, &cauchy).unwrap(),
    ];
    let decoded = DenseDecoder::decode(&config, 0, 4, &equations).unwrap();
    let expected: Vec<_> = systematic
        .iter()
        .map(|packet| packet.payload().to_vec())
        .collect();
    assert_eq!(decoded, expected);
}

#[test]
fn dense_oracle_reports_rank_and_inconsistency() {
    let config = test_config();
    let first = PacketEquation::systematic(&config, 0, vec![1; config.symbol_len()]).unwrap();
    assert_eq!(
        DenseDecoder::decode(&config, 0, 2, std::slice::from_ref(&first)),
        Err(DecodeError::InsufficientRank {
            rank: 1,
            required: 2,
        })
    );

    let conflicting = PacketEquation::systematic(&config, 0, vec![2; config.symbol_len()]).unwrap();
    assert_eq!(
        DenseDecoder::decode(&config, 0, 1, &[first, conflicting]),
        Err(DecodeError::InconsistentEquation)
    );
}

#[test]
fn dense_oracle_rejects_unknown_contributions() {
    let config = test_config();
    let outside = PacketEquation::systematic(&config, 2, vec![0; config.symbol_len()]).unwrap();
    assert_eq!(
        DenseDecoder::decode(&config, 0, 2, &[outside]),
        Err(DecodeError::NonzeroOutsideTarget { source_sequence: 2 })
    );
}
