//! Edge-case, error-precedence, `Debug`, and API-surface coverage tests across
//! encoder, dense decoder, incremental decoder, and recoder.

use ccrlnc::{
    BasisError, Config, DecodeError, DecoderError, DecoderEvent, DecoderEventRef, DenseDecoder,
    EncodeError, Gf256, IncrementalDecoder, Innovation, PacketEquation, PacketError, RecodeError,
    Recoder, SourceEncoder, SourcePacket, SourceRepairPacket, SystematicPacket, ValidatedConfig,
};

fn small_config() -> ValidatedConfig {
    Config {
        encoding_window: 4,
        decoding_window: 8,
        source_packets_per_repair: 2,
        recoding_window: 4,
        symbol_len: 8,
        sequence_bits: 16,
        max_reordering: 8,
    }
    .validate()
    .unwrap()
}

#[test]
fn debug_impls_and_config_accessors_work() {
    let config = small_config();
    let encoder = SourceEncoder::new(config.clone());
    let decoder = IncrementalDecoder::new(config.clone());
    let recoder = Recoder::new(config.clone());
    let dense = DenseDecoder;

    assert_eq!(encoder.config(), &config);
    assert_eq!(decoder.config(), &config);
    assert_eq!(recoder.config(), &config);
    assert!(recoder.is_empty());

    assert!(format!("{encoder:?}").contains("SourceEncoder"));
    assert!(format!("{decoder:?}").contains("IncrementalDecoder"));
    assert!(format!("{recoder:?}").contains("Recoder"));
    assert!(format!("{dense:?}").contains("DenseDecoder"));
}

#[test]
fn source_encoder_validates_buffer_lengths_and_sequence_exhaustion() {
    let config = small_config();
    let mut encoder = SourceEncoder::new(config.clone());
    let mut wrong_buf = vec![0u8; config.symbol_len() - 1];

    assert_eq!(
        encoder.push_source_raw(&wrong_buf),
        Err(EncodeError::WrongPayloadLength {
            expected: config.symbol_len(),
            actual: wrong_buf.len(),
        })
    );
    assert_eq!(
        encoder.generate_repair_into(&mut wrong_buf),
        Err(EncodeError::RepairNotDue)
    );
    assert_eq!(encoder.generate_repair(), Err(EncodeError::RepairNotDue));

    let payload = vec![0x5a; config.symbol_len()];
    assert_eq!(encoder.push_source_raw(&payload), Ok(0));
    assert_eq!(encoder.push_source_raw(&payload), Ok(1));
    assert!(encoder.repair_due());
    assert_eq!(
        encoder.generate_repair_into(&mut wrong_buf),
        Err(EncodeError::WrongPayloadLength {
            expected: config.symbol_len(),
            actual: wrong_buf.len(),
        })
    );
    let mut repair = vec![0u8; config.symbol_len()];
    assert_eq!(encoder.generate_repair_into(&mut repair), Ok(1));
}

#[test]
fn dense_decoder_validates_inputs_and_empty_equations_and_error_precedence() {
    let config = small_config();
    let other_config = Config {
        symbol_len: 9,
        ..Config::default()
    }
    .validate()
    .unwrap();

    assert_eq!(
        DenseDecoder::decode(&config, 0, 0, &[]),
        Err(DecodeError::ZeroSourceCount)
    );
    assert_eq!(
        DenseDecoder::decode(&config, 0, config.decoding_window() + 1, &[]),
        Err(DecodeError::TooManySources {
            count: config.decoding_window() + 1,
            maximum: config.decoding_window(),
        })
    );
    assert_eq!(
        DenseDecoder::decode(&config, u64::MAX, 2, &[]),
        Err(DecodeError::TargetSequenceOverflow)
    );
    assert_eq!(
        DenseDecoder::decode(&config, 0, 2, &[]),
        Err(DecodeError::InsufficientRank {
            rank: 0,
            required: 2,
        })
    );

    let wrong_ctx = PacketEquation::systematic(&other_config, 0, vec![1; 9]).unwrap();
    assert_eq!(
        DenseDecoder::decode(&config, 0, 2, &[wrong_ctx]),
        Err(DecodeError::ContextMismatch {
            expected: config.context(),
            actual: other_config.context(),
        })
    );

    // Rank-deficient AND inconsistent: inconsistency must take precedence.
    let eq_a = PacketEquation::systematic(&config, 0, vec![1; 8]).unwrap();
    let eq_b = PacketEquation::systematic(&config, 0, vec![2; 8]).unwrap();
    assert_eq!(
        DenseDecoder::decode(&config, 0, 3, &[eq_a, eq_b]),
        Err(DecodeError::InconsistentEquation)
    );

    // Underdetermined consistent system reports InsufficientRank.
    let eq_c = PacketEquation::systematic(&config, 1, vec![3; 8]).unwrap();
    let zero_coeff_eq = PacketEquation::new(
        &config,
        0,
        vec![Gf256::from_raw(1), Gf256::ZERO, Gf256::from_raw(1)],
        vec![5; 8],
    )
    .unwrap();
    assert_eq!(
        DenseDecoder::decode(&config, 0, 4, &[eq_c, zero_coeff_eq]),
        Err(DecodeError::InsufficientRank {
            rank: 2,
            required: 4,
        })
    );
}

#[test]
fn incremental_decoder_event_variants_raw_paths_and_reorder_settlement() {
    let config = small_config();
    let mut encoder = SourceEncoder::new(config.clone());
    let mut sys = Vec::new();
    let mut rep = Vec::new();
    for i in 0..4u8 {
        sys.push(encoder.push_source(&[i + 1; 8]).unwrap());
        if encoder.repair_due() {
            rep.push(encoder.generate_repair().unwrap());
        }
    }

    // Exercise *_with_events variants.
    let mut dec = IncrementalDecoder::new(config.clone());
    let mut events = Vec::new();
    dec.push_systematic_with_events(&sys[0], &mut events)
        .unwrap();
    assert_eq!(events.len(), 1);
    dec.push_repair_with_events(&rep[0], &mut events).unwrap();
    assert_eq!(events.len(), 1);

    let mut rec = Recoder::new(config.clone());
    rec.push_source_packet(&SourcePacket::Systematic(sys[0].clone()))
        .unwrap();
    rec.push_source_packet(&SourcePacket::Repair(rep[0].clone()))
        .unwrap();
    let recoded = rec
        .recode(&[Gf256::from_raw(2), Gf256::from_raw(3)])
        .unwrap();
    dec.push_recoded_with_events(&recoded, &mut events).unwrap();
    dec.push_equation_with_events(recoded.equation(), &mut events)
        .unwrap();
    let mut raw_events = 0usize;
    dec.push_recoded_with(&recoded, |_| raw_events += 1)
        .unwrap();
    let _ = raw_events;
    let mut borrowed_seen = 0usize;
    dec.push_equation_raw_with(
        recoded.equation().first_source(),
        recoded.equation().coefficients(),
        recoded.equation().payload(),
        |_| borrowed_seen += 1,
    )
    .unwrap();
    assert_eq!(borrowed_seen, 0);

    // Wrong payload length on raw systematic.
    assert_eq!(
        dec.push_systematic_raw_with(0, &[1, 2, 3], |_| {}),
        Err(DecoderError::Basis(BasisError::WrongPayloadLength {
            expected: 8,
            actual: 3,
        }))
    );

    // Non-empty reorder ring across both short-range and wide-range jumps.
    let mut dec_short = IncrementalDecoder::new(config.clone());
    dec_short
        .push_systematic_raw_with(2, &[2; 8], |_| {})
        .unwrap();
    dec_short
        .push_systematic_raw_with(5, &[5; 8], |_| {})
        .unwrap();
    let mut settled = Vec::new();
    dec_short
        .push_systematic_raw_with(10, &[10; 8], |ev| {
            settled.push((
                match ev {
                    DecoderEventRef::Decoded {
                        source_sequence, ..
                    } => source_sequence,
                    DecoderEventRef::Lost { source_sequence } => source_sequence,
                    DecoderEventRef::LostRange { first_source, .. } => first_source,
                },
                matches!(ev, DecoderEventRef::Decoded { .. }),
                matches!(ev, DecoderEventRef::Lost { .. }),
                matches!(ev, DecoderEventRef::LostRange { .. }),
            ));
        })
        .unwrap();
    // Window advances to [3, 10]: LostRange(0..2) then Decoded(2).
    assert_eq!(
        settled,
        vec![(0, false, false, true), (2, true, false, false)]
    );

    // Wide jump with buffered item inside (start, limit) triggers full tag scan.
    let mut dec_wide = IncrementalDecoder::new(config.clone());
    dec_wide
        .push_systematic_raw_with(4, &[4; 8], |_| {})
        .unwrap();
    dec_wide
        .push_systematic_raw_with(100, &[100; 8], |ev| {
            settled.push((
                match ev {
                    DecoderEventRef::Decoded {
                        source_sequence, ..
                    } => source_sequence,
                    DecoderEventRef::Lost { source_sequence } => source_sequence,
                    DecoderEventRef::LostRange { first_source, .. } => first_source,
                },
                matches!(ev, DecoderEventRef::Decoded { .. }),
                matches!(ev, DecoderEventRef::Lost { .. }),
                matches!(ev, DecoderEventRef::LostRange { .. }),
            ));
        })
        .unwrap();
    assert!(
        settled
            .iter()
            .any(|&(seq, is_dec, _, _)| seq == 4 && is_dec)
    );

    // Also test non-empty ReorderRing releasing Lost then Decoded via push_systematic.
    let mut dec_gap = IncrementalDecoder::new(config.clone());
    let mut gap_events = Vec::new();
    dec_gap
        .push_systematic_with_events(
            &SystematicPacket::new(&config, 1, vec![1; 8]).unwrap(),
            &mut gap_events,
        )
        .unwrap();
    dec_gap
        .push_systematic_with_events(
            &SystematicPacket::new(&config, 8, vec![8; 8]).unwrap(),
            &mut gap_events,
        )
        .unwrap();
    assert_eq!(
        gap_events,
        vec![
            DecoderEvent::Lost { source_sequence: 0 },
            DecoderEvent::Decoded {
                source_sequence: 1,
                payload: vec![1; 8],
            },
        ]
    );
    dec_gap
        .push_systematic_with_events(
            &SystematicPacket::new(&config, 10, vec![10; 8]).unwrap(),
            &mut gap_events,
        )
        .unwrap();
    assert_eq!(gap_events, vec![DecoderEvent::Lost { source_sequence: 2 }]);

    // Same endpoint (shift == 0) keeps basis intact, and inserting duplicate unit works.
    let dup = dec_gap
        .push_systematic_raw_with(10, &[10; 8], |_| {})
        .unwrap();
    assert_eq!(dup.innovation, Innovation::Dependent);

    // Invalid repair endpoint is rejected cleanly.
    assert_eq!(
        dec_gap.push_repair_raw_with(2, &[0; 8], |_| {}),
        Err(DecoderError::Packet(PacketError::InvalidRepairEndpoint {
            endpoint: 2,
            source_packets_per_repair: 2,
        }))
    );

    // Leading zero test through SlidingEchelon by inserting a repair whose early span
    // aligns below window_start after advance (valid since coefficient is nonzero only inside).
    let mut dec_lead = IncrementalDecoder::new(config.clone());
    dec_lead
        .push_systematic_raw_with(10, &[10; 8], |_| {})
        .unwrap();
    assert_eq!(dec_lead.window_start(), 3);
    let mut events_lead = Vec::new();
    let eq = PacketEquation::new(
        &config,
        3,
        vec![Gf256::from_raw(1), Gf256::ZERO, Gf256::from_raw(2)],
        vec![7; 8],
    )
    .unwrap();
    dec_lead
        .push_equation_with_events(&eq, &mut events_lead)
        .unwrap();

    // Ensure SourceRepairPacket rejects wrong payload len via push_repair_with.
    let bad_rep = SourceRepairPacket::new(&config, 1, vec![0; 8]).unwrap();
    let other_cfg = Config {
        encoding_window: 2,
        decoding_window: 8,
        source_packets_per_repair: 2,
        recoding_window: 2,
        symbol_len: 8,
        sequence_bits: 16,
        max_reordering: 8,
    }
    .validate()
    .unwrap();
    let mut dec_other = IncrementalDecoder::new(other_cfg);
    assert!(matches!(
        dec_other.push_repair_with(&bad_rep, |_| {}),
        Err(DecoderError::Packet(PacketError::ContextMismatch { .. }))
    ));
}

#[test]
fn recoder_raw_error_paths_and_zero_weight_skip() {
    let config = small_config();
    let mut rec = Recoder::new(config.clone());
    let mut coeffs = Vec::with_capacity(config.recoding_window());
    let mut payload = vec![0u8; config.symbol_len()];

    // Wrong payload length on raw systematic and recode_into.
    assert_eq!(
        rec.push_systematic_raw(0, &[1, 2]),
        Err(RecodeError::Basis(BasisError::WrongPayloadLength {
            expected: 8,
            actual: 2,
        }))
    );
    rec.push_systematic_raw(0, &[1; 8]).unwrap();
    rec.push_systematic_raw(1, &[2; 8]).unwrap();
    assert!(!rec.is_empty());

    assert_eq!(
        rec.recode_into(&[Gf256::ONE], &mut coeffs, &mut payload),
        Err(RecodeError::WrongCoefficientCount {
            expected: 2,
            actual: 1,
        })
    );
    assert_eq!(
        rec.recode_into(&[Gf256::ONE, Gf256::ZERO], &mut coeffs, &mut payload[..3]),
        Err(RecodeError::Basis(BasisError::WrongPayloadLength {
            expected: 8,
            actual: 3,
        }))
    );
    assert_eq!(
        rec.recode_into(&[Gf256::ZERO, Gf256::ZERO], &mut coeffs, &mut payload),
        Err(RecodeError::ZeroCombination)
    );

    // Zero weight is skipped cleanly while nonzero row is emitted.
    let first = rec
        .recode_into(
            &[Gf256::ZERO, Gf256::from_raw(3)],
            &mut coeffs,
            &mut payload,
        )
        .unwrap();
    assert_eq!(first, 1);
    assert_eq!(coeffs, vec![Gf256::from_raw(3)]);

    // Raw equation path validates inputs and updates rank.
    assert_eq!(
        rec.push_equation_raw(0, &[], &[0; 8]),
        Err(RecodeError::Packet(PacketError::EmptyCoefficients))
    );
    let update = rec
        .push_equation_raw(2, &[Gf256::from_raw(1), Gf256::from_raw(2)], &[4; 8])
        .unwrap();
    assert_eq!(update.rank, 3);
    assert_eq!(
        rec.push_repair_raw(2, &[0; 8]),
        Err(RecodeError::Packet(PacketError::InvalidRepairEndpoint {
            endpoint: 2,
            source_packets_per_repair: 2,
        }))
    );
}
