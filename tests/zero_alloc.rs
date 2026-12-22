//! Steady-state allocation proof: after warm-up/construction, raw encoding,
//! raw incremental decoding (clean, 10% loss, and out-of-order), and raw
//! recoding perform zero heap allocations. Counted with a thread-local
//! counting global allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use ccrlnc::{Config, DecoderEventRef, Gf256, IncrementalDecoder, Recoder, SourceEncoder};

/// A global allocator that counts calls to `alloc` on the current thread.
struct CountingAllocator;

thread_local! {
    // Per-thread tally: libtest runs each `#[test]` on its own worker thread,
    // so a process-global counter would also see the harness thread's
    // allocations. A const initializer keeps this off the lazy-init path so
    // touching it inside the allocator hook never re-enters `alloc`.
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

// SAFETY:
// ALLOCATION CONTRACT
// SINCE: allocation and deallocation forward unchanged layouts and pointers to
//        `System`, and the default zeroed/reallocation methods use those hooks.
// THUS: returned storage and its release obey the `GlobalAlloc` contract.
// THREAD SAFETY
// SINCE: the counter is thread-local and `System` supports concurrent calls.
// THUS: allocator calls do not race on shared mutable state.
// UNWINDING
// SINCE: the const `Cell` has no destructor, `try_with` handles unavailable TLS,
//        and the counter uses wrapping arithmetic.
// THUS: bookkeeping cannot unwind from an allocator callback.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get().wrapping_add(1)));
        // SAFETY:
        // ALLOCATION CONTRACT
        // SINCE: the `GlobalAlloc::alloc` caller supplies a nonzero valid layout.
        // THUS: forwarding that layout satisfies `System.alloc`'s requirements.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY:
        // MEMORY VALIDITY
        // SINCE: the `GlobalAlloc::dealloc` caller supplies a live pointer returned
        //        by this allocator, whose storage comes exclusively from `System`.
        // THUS: `System.dealloc` receives a pointer it owns and may release.
        // ALIGNMENT
        // SINCE: the caller supplies the original allocation layout unchanged.
        // THUS: the size and alignment match the allocation being released.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn count_of(f: &mut dyn FnMut()) -> u64 {
    let before = ALLOCATIONS.with(Cell::get);
    f();
    ALLOCATIONS.with(Cell::get).wrapping_sub(before)
}

fn make_payload(source: u64, symbol_len: usize) -> Vec<u8> {
    (0..symbol_len)
        .map(|offset| {
            source
                .wrapping_mul(31)
                .wrapping_add((offset as u64).wrapping_mul(17)) as u8
        })
        .collect()
}

#[test]
fn steady_state_encode_decode_recode_allocates_nothing() {
    let config = Config::default().validate().unwrap();
    let sym_len = config.symbol_len();
    let source_count = 512u64;

    let sources: Vec<Vec<u8>> = (0..source_count)
        .map(|seq| make_payload(seq, sym_len))
        .collect();
    let mut repairs: Vec<(u64, Vec<u8>)> = Vec::new();

    // ---- Encoder: raw steady-state push_source_raw + generate_repair_into ----
    let mut encoder = SourceEncoder::new(config.clone());
    let mut repair_buf = vec![0u8; sym_len];

    // Warm through the first window wrap.
    for seq in 0..config.encoding_window() as u64 {
        encoder.push_source_raw(&sources[seq as usize]).unwrap();
        if encoder.repair_due() {
            let endpoint = encoder.generate_repair_into(&mut repair_buf).unwrap();
            repairs.push((endpoint, repair_buf.clone()));
        }
    }

    let encode_allocs = count_of(&mut || {
        for seq in config.encoding_window() as u64..source_count {
            let assigned = encoder.push_source_raw(&sources[seq as usize]).unwrap();
            assert_eq!(assigned, seq);
            if encoder.repair_due() {
                let endpoint = encoder.generate_repair_into(&mut repair_buf).unwrap();
                assert_eq!(endpoint, seq);
            }
        }
    });
    assert_eq!(encode_allocs, 0, "steady-state raw encoding");

    // Finish collecting repairs for decoder/recoder streams.
    let mut full_encoder = SourceEncoder::new(config.clone());
    let mut stream_repairs: Vec<(u64, Vec<u8>)> = Vec::new();
    for seq in 0..source_count {
        full_encoder
            .push_source_raw(&sources[seq as usize])
            .unwrap();
        if full_encoder.repair_due() {
            let endpoint = full_encoder.generate_repair_into(&mut repair_buf).unwrap();
            stream_repairs.push((endpoint, repair_buf.clone()));
        }
    }

    // ---- Decoder: clean systematic stream ----
    let mut dec_clean = IncrementalDecoder::new(config.clone());
    let mut decoded_count = 0usize;
    let clean_allocs = count_of(&mut || {
        for seq in 0..source_count {
            dec_clean
                .push_systematic_raw_with(seq, &sources[seq as usize], |event| {
                    if let DecoderEventRef::Decoded {
                        source_sequence,
                        payload,
                    } = event
                    {
                        assert_eq!(payload, sources[source_sequence as usize].as_slice());
                        decoded_count += 1;
                    }
                })
                .unwrap();
        }
    });
    assert_eq!(clean_allocs, 0, "steady-state clean raw decoding");
    assert_eq!(decoded_count, source_count as usize);

    // ---- Decoder: 10% systematic loss recovered by raw repairs ----
    let mut dec_loss = IncrementalDecoder::new(config.clone());
    let mut repair_iter = stream_repairs.iter().peekable();
    let mut loss_decoded = 0usize;
    let loss_allocs = count_of(&mut || {
        for seq in 0..source_count {
            if seq % 10 != 3 {
                dec_loss
                    .push_systematic_raw_with(seq, &sources[seq as usize], |event| {
                        if let DecoderEventRef::Decoded {
                            source_sequence,
                            payload,
                        } = event
                        {
                            assert_eq!(payload, sources[source_sequence as usize].as_slice());
                            loss_decoded += 1;
                        }
                    })
                    .unwrap();
            }
            if let Some((endpoint, _)) = repair_iter.peek()
                && *endpoint == seq
            {
                let (endpoint, payload) = repair_iter.next().unwrap();
                dec_loss
                    .push_repair_raw_with(*endpoint, payload, |event| {
                        if let DecoderEventRef::Decoded {
                            source_sequence,
                            payload,
                        } = event
                        {
                            assert_eq!(payload, sources[source_sequence as usize].as_slice());
                            loss_decoded += 1;
                        }
                    })
                    .unwrap();
            }
        }
    });
    assert_eq!(loss_allocs, 0, "steady-state 10% loss raw decoding");
    assert!(
        loss_decoded > 450,
        "expected most sources decoded, got {loss_decoded}"
    );

    // ---- Decoder: out-of-order systematic delivery (exercises ReorderRing) ----
    let mut dec_ooo = IncrementalDecoder::new(config.clone());
    let mut ooo_decoded = 0usize;
    let ooo_allocs = count_of(&mut || {
        for base in (0..source_count).step_by(4) {
            for offset in [3u64, 1, 2, 0] {
                let seq = base + offset;
                dec_ooo
                    .push_systematic_raw_with(seq, &sources[seq as usize], |event| {
                        if let DecoderEventRef::Decoded {
                            source_sequence,
                            payload,
                        } = event
                        {
                            assert_eq!(payload, sources[source_sequence as usize].as_slice());
                            ooo_decoded += 1;
                        }
                    })
                    .unwrap();
            }
        }
    });
    assert_eq!(ooo_allocs, 0, "steady-state out-of-order raw decoding");
    assert_eq!(ooo_decoded, source_count as usize);

    // ---- Recoder: raw ingest + recode_into + hop-2 push_equation_raw ----
    let mut hop1 = Recoder::new(config.clone());
    let mut hop2 = Recoder::new(config.clone());
    let mut coeffs_buf = Vec::with_capacity(config.recoding_window());
    let mut recode_payload = vec![0u8; sym_len];
    let mut weights_buf = Vec::with_capacity(config.recoding_window());
    let mut repair_iter = stream_repairs.iter().peekable();
    let mut recoded_packets = 0usize;

    let recode_allocs = count_of(&mut || {
        for seq in 0..source_count {
            if seq % 10 != 3 {
                hop1.push_systematic_raw(seq, &sources[seq as usize])
                    .unwrap();
            }
            if let Some((endpoint, _)) = repair_iter.peek()
                && *endpoint == seq
            {
                let (endpoint, payload) = repair_iter.next().unwrap();
                hop1.push_repair_raw(*endpoint, payload).unwrap();
                let rank = hop1.rank();
                if rank > 0 {
                    weights_buf.clear();
                    for idx in 0..rank {
                        weights_buf.push(Gf256::from_raw(
                            (idx as u8).wrapping_mul(37).wrapping_add(1),
                        ));
                    }
                    let first_source = hop1
                        .recode_into(&weights_buf, &mut coeffs_buf, &mut recode_payload)
                        .unwrap();
                    hop2.push_equation_raw(first_source, &coeffs_buf, &recode_payload)
                        .unwrap();
                    recoded_packets += 1;
                }
            }
        }
    });
    assert_eq!(recode_allocs, 0, "steady-state raw recoding");
    assert_eq!(recoded_packets, stream_repairs.len());
}
