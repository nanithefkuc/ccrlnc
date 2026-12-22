use ccrlnc::{
    BasisError, CauchyAllocator, Config, DecodeError, DecoderError, DecoderEvent, DenseDecoder,
    IncrementalDecoder, Innovation, PacketEquation, PacketError, Recoder, SourceEncoder,
    SourceRepairPacket, SystematicPacket, ValidatedConfig,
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
        .map(|offset| source.wrapping_mul(29).wrapping_add(offset as u8))
        .collect()
}

fn encoded_block() -> (
    ValidatedConfig,
    Vec<SystematicPacket>,
    Vec<SourceRepairPacket>,
    Vec<PacketEquation>,
) {
    let config = test_config();
    let mut encoder = SourceEncoder::new(config.clone());
    let mut systematic = Vec::new();
    let mut repairs = Vec::new();
    for source in 0..4 {
        systematic.push(
            encoder
                .push_source(&payload(source, config.symbol_len()))
                .unwrap(),
        );
        if encoder.repair_due() {
            repairs.push(encoder.generate_repair().unwrap());
        }
    }
    let cauchy = CauchyAllocator::new(&config);
    let mut equations: Vec<_> = systematic
        .iter()
        .map(|packet| packet.equation(&config).unwrap())
        .collect();
    equations.extend(
        repairs
            .iter()
            .map(|packet| packet.equation(&config, &cauchy).unwrap()),
    );
    (config, systematic, repairs, equations)
}

fn subsets_of_size(item_count: usize, subset_size: usize) -> Vec<Vec<usize>> {
    use wchannel::pattern::{first_combination, next_combination};

    let mut subsets = Vec::new();
    let mut indices = vec![0usize; subset_size];
    first_combination(&mut indices, item_count);
    loop {
        subsets.push(indices.clone());
        if !next_combination(&mut indices, item_count) {
            return subsets;
        }
    }
}

fn permutations(values: &[usize]) -> Vec<Vec<usize>> {
    fn visit(values: &mut [usize], position: usize, output: &mut Vec<Vec<usize>>) {
        if position == values.len() {
            output.push(values.to_vec());
            return;
        }
        for index in position..values.len() {
            values.swap(position, index);
            visit(values, position + 1, output);
            values.swap(position, index);
        }
    }

    let mut values = values.to_vec();
    let mut output = Vec::new();
    visit(&mut values, 0, &mut output);
    output
}

#[test]
fn incremental_decoding_matches_the_dense_oracle_for_all_four_packet_subsets() {
    let (config, systematic, _, equations) = encoded_block();
    let expected: Vec<_> = systematic
        .iter()
        .map(|packet| packet.payload().to_vec())
        .collect();

    for subset in subsets_of_size(equations.len(), 4) {
        let selected: Vec<_> = subset
            .iter()
            .map(|&index| equations[index].clone())
            .collect();
        let dense = DenseDecoder::decode(&config, 0, 4, &selected);
        for order in permutations(&(0..selected.len()).collect::<Vec<_>>()) {
            let mut decoder = IncrementalDecoder::new(config.clone());
            let mut recoder = Recoder::new(config.clone());
            let mut decoder_events = Vec::new();
            for &index in &order {
                decoder_events.extend(decoder.push_equation(&selected[index]).unwrap().events);
                recoder.push_equation(&selected[index]).unwrap();
            }

            match &dense {
                Ok(decoded) => {
                    assert_eq!(decoded, &expected, "subset={subset:?}, order={order:?}");
                    assert_eq!(recoder.rank(), 4, "subset={subset:?}, order={order:?}");
                    let decoder_payloads: Vec<_> = decoder_events
                        .into_iter()
                        .map(|event| match event {
                            DecoderEvent::Decoded { payload, .. } => payload,
                            event => panic!("unexpected decoder event: {event:?}"),
                        })
                        .collect();
                    assert_eq!(
                        decoder_payloads, expected,
                        "subset={subset:?}, order={order:?}"
                    );
                }
                Err(DecodeError::InsufficientRank { rank, required: 4 }) => {
                    assert_eq!(decoder.rank(), *rank, "subset={subset:?}, order={order:?}");
                    assert_eq!(recoder.rank(), *rank, "subset={subset:?}, order={order:?}");
                }
                other => panic!("unexpected dense result for subset {subset:?}: {other:?}"),
            }
        }
    }
}

#[test]
fn incremental_decoder_recovers_erased_sources_and_delivers_in_order() {
    let (config, systematic, repairs, _) = encoded_block();
    let mut decoder = IncrementalDecoder::new(config);

    let first = decoder.push_systematic(&systematic[1]).unwrap();
    assert!(first.events.is_empty());
    assert!(matches!(
        first.innovation,
        Innovation::Innovative { pivot_source: 1 }
    ));

    let recovered_first = decoder.push_repair(&repairs[0]).unwrap();
    assert_eq!(
        recovered_first.events,
        vec![
            DecoderEvent::Decoded {
                source_sequence: 0,
                payload: systematic[0].payload().to_vec(),
            },
            DecoderEvent::Decoded {
                source_sequence: 1,
                payload: systematic[1].payload().to_vec(),
            },
        ]
    );

    let third = decoder.push_systematic(&systematic[3]).unwrap();
    assert!(third.events.is_empty());
    let recovered_second = decoder.push_repair(&repairs[1]).unwrap();
    assert_eq!(
        recovered_second.events,
        vec![
            DecoderEvent::Decoded {
                source_sequence: 2,
                payload: systematic[2].payload().to_vec(),
            },
            DecoderEvent::Decoded {
                source_sequence: 3,
                payload: systematic[3].payload().to_vec(),
            },
        ]
    );
    assert_eq!(decoder.next_delivery(), Some(4));

    let duplicate = decoder.push_systematic(&systematic[1]).unwrap();
    assert_eq!(duplicate.innovation, Innovation::Dependent);
    assert!(duplicate.events.is_empty());
}

#[test]
fn caller_owned_event_storage_matches_owned_updates_and_is_reused() {
    let (config, systematic, repairs, _) = encoded_block();
    let packets = [
        ccrlnc::SourcePacket::Systematic(systematic[1].clone()),
        ccrlnc::SourcePacket::Repair(repairs[0].clone()),
        ccrlnc::SourcePacket::Systematic(systematic[3].clone()),
        ccrlnc::SourcePacket::Repair(repairs[1].clone()),
    ];
    let mut owned_decoder = IncrementalDecoder::new(config.clone());
    let mut reused_decoder = IncrementalDecoder::new(config);
    let mut events = Vec::with_capacity(4);
    let initial_capacity = events.capacity();

    for packet in &packets {
        let owned = owned_decoder.push_source_packet(packet).unwrap();
        let status = reused_decoder
            .push_source_packet_with_events(packet, &mut events)
            .unwrap();
        assert_eq!(status.innovation, owned.innovation);
        assert_eq!(status.rank, owned.rank);
        assert_eq!(events, owned.events);
        assert_eq!(events.capacity(), initial_capacity);
    }
}

#[test]
fn decoder_declares_expired_gaps_lost_before_later_decodes() {
    let config = Config {
        encoding_window: 2,
        decoding_window: 3,
        source_packets_per_repair: 1,
        recoding_window: 2,
        symbol_len: 4,
        sequence_bits: 8,
        max_reordering: 2,
    }
    .validate()
    .unwrap();
    let source_one = SystematicPacket::new(&config, 1, vec![1; 4]).unwrap();
    let source_three = SystematicPacket::new(&config, 3, vec![3; 4]).unwrap();
    let source_five = SystematicPacket::new(&config, 5, vec![5; 4]).unwrap();
    let mut decoder = IncrementalDecoder::new(config);

    assert!(
        decoder
            .push_systematic(&source_one)
            .unwrap()
            .events
            .is_empty()
    );
    assert_eq!(
        decoder.push_systematic(&source_three).unwrap().events,
        vec![
            DecoderEvent::Lost { source_sequence: 0 },
            DecoderEvent::Decoded {
                source_sequence: 1,
                payload: vec![1; 4],
            },
        ]
    );
    assert_eq!(decoder.window_start(), 1);

    assert_eq!(
        decoder.push_systematic(&source_five).unwrap().events,
        vec![
            DecoderEvent::Lost { source_sequence: 2 },
            DecoderEvent::Decoded {
                source_sequence: 3,
                payload: vec![3; 4],
            },
        ]
    );
    assert_eq!(decoder.window_start(), 3);
    assert_eq!(decoder.next_delivery(), Some(4));
}

#[test]
fn decoder_compresses_large_runs_of_expired_sources() {
    let config = Config {
        encoding_window: 2,
        decoding_window: 3,
        source_packets_per_repair: 1,
        recoding_window: 2,
        symbol_len: 4,
        sequence_bits: 8,
        max_reordering: 2,
    }
    .validate()
    .unwrap();
    let distant = SystematicPacket::new(&config, 100, vec![100; 4]).unwrap();
    let mut decoder = IncrementalDecoder::new(config);
    assert_eq!(
        decoder.push_systematic(&distant).unwrap().events,
        vec![DecoderEvent::LostRange {
            first_source: 0,
            end_source: 98,
        }]
    );
    assert_eq!(decoder.next_delivery(), Some(98));
}

#[test]
fn decoder_rejects_old_equations_and_conflicting_payloads() {
    let config = Config {
        encoding_window: 2,
        decoding_window: 3,
        source_packets_per_repair: 1,
        recoding_window: 2,
        symbol_len: 4,
        sequence_bits: 8,
        max_reordering: 2,
    }
    .validate()
    .unwrap();
    let mut decoder = IncrementalDecoder::new(config.clone());
    let source_zero = SystematicPacket::new(&config, 0, vec![0; 4]).unwrap();
    let source_three = SystematicPacket::new(&config, 3, vec![3; 4]).unwrap();
    decoder.push_systematic(&source_zero).unwrap();
    decoder.push_systematic(&source_three).unwrap();
    assert_eq!(
        decoder.push_systematic(&source_zero),
        Err(DecoderError::Basis(BasisError::NonzeroOutsideWindow {
            source_sequence: 0,
        }))
    );

    let conflicting = SystematicPacket::new(&config, 3, vec![4; 4]).unwrap();
    let update = decoder.push_systematic(&conflicting).unwrap();
    assert_eq!(update.innovation, Innovation::Inconsistent);
    assert!(update.events.is_empty());
}

#[test]
fn malformed_newer_equation_does_not_advance_decoder_state() {
    let config = Config {
        encoding_window: 2,
        decoding_window: 3,
        source_packets_per_repair: 1,
        recoding_window: 2,
        symbol_len: 4,
        sequence_bits: 8,
        max_reordering: 2,
    }
    .validate()
    .unwrap();
    let other_config = Config {
        symbol_len: 5,
        ..Config::default()
    }
    .validate()
    .unwrap();
    let malformed = PacketEquation::systematic(&other_config, 10, vec![9; 5]).unwrap();
    let mut decoder = IncrementalDecoder::new(config);

    assert_eq!(
        decoder.push_equation(&malformed),
        Err(DecoderError::Packet(PacketError::ContextMismatch {
            expected: decoder.config().context(),
            actual: other_config.context(),
        }))
    );
    assert_eq!(decoder.window_start(), 0);
    assert_eq!(decoder.latest_endpoint(), None);
    assert_eq!(decoder.next_delivery(), Some(0));
    assert_eq!(decoder.rank(), 0);
}

#[test]
fn decoder_can_finish_at_the_final_u64_coordinate() {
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
    let final_source = SystematicPacket::new(&config, u64::MAX, vec![42]).unwrap();
    let mut decoder = IncrementalDecoder::new(config);
    let update = decoder.push_systematic(&final_source).unwrap();
    assert_eq!(
        update.events,
        vec![
            DecoderEvent::LostRange {
                first_source: 0,
                end_source: u64::MAX,
            },
            DecoderEvent::Decoded {
                source_sequence: u64::MAX,
                payload: vec![42],
            },
        ]
    );
    assert_eq!(decoder.next_delivery(), None);
}

#[test]
fn wchannel_delivery_queue_prescribed_loss_and_reordering_recovers_block() {
    use wchannel::packet::{CopyPlan, DeliveryParams, DeliveryQueue, LossModel};
    use wchannel::rng::Seed;

    let (config, systematic, _, equations) = encoded_block();
    let expected: Vec<_> = systematic
        .iter()
        .map(|packet| packet.payload().to_vec())
        .collect();

    let mut queue: DeliveryQueue<usize> = DeliveryQueue::new(
        Seed::new(0xCC21_9C01).stream(0),
        DeliveryParams {
            loss: LossModel::None,
            ..Default::default()
        },
    )
    .unwrap();

    // Prescribe 2 dropped systematic packets (indices 1, 3) plus bounded reordering on survivors.
    let delays = [3.0, -1.0, 1.0, -1.0, 2.0, 0.5];
    for (idx, &d) in delays.iter().enumerate() {
        let send_time = idx as f64;
        if d < 0.0 {
            queue
                .submit_plan(idx, send_time, &[CopyPlan::dropped(0)])
                .unwrap();
        } else {
            let plan = CopyPlan::delivered(0, send_time, d).unwrap();
            queue.submit_plan(idx, send_time, &[plan]).unwrap();
        }
    }

    let mut decoder = IncrementalDecoder::new(config);
    let mut recovered = Vec::new();
    queue
        .drain_all(|arr| {
            let update = decoder.push_equation(&equations[*arr.payload]).unwrap();
            for ev in update.events {
                if let DecoderEvent::Decoded {
                    source_sequence,
                    payload,
                } = ev
                {
                    recovered.push((source_sequence, payload));
                }
            }
        })
        .unwrap();

    recovered.sort_by_key(|(seq, _)| *seq);
    let payloads: Vec<_> = recovered.into_iter().map(|(_, p)| p).collect();
    assert_eq!(payloads, expected);
}
