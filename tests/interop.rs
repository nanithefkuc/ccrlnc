//! Frozen wire-compatibility fingerprints for GF(256) `0x11B`, Cauchy
//! coefficients, source repair payloads, and two-hop recoded packets.

use ccrlnc::{CauchyAllocator, Config, Gf256, Recoder, SourceEncoder, ValidatedConfig};

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

struct Fnv64(u64);

impl Fnv64 {
    fn new() -> Self {
        Self(FNV_OFFSET)
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(FNV_PRIME);
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.write_bytes(&value.to_le_bytes());
    }

    fn finish(self) -> u64 {
        self.0
    }
}

fn oracle_mul(mut a: u8, mut b: u8) -> u8 {
    let mut out = 0u8;
    while b != 0 {
        if (b & 1) != 0 {
            out ^= a;
        }
        let carry = (a & 0x80) != 0;
        a <<= 1;
        if carry {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    out
}

fn small_config() -> ValidatedConfig {
    Config {
        encoding_window: 4,
        decoding_window: 8,
        source_packets_per_repair: 2,
        recoding_window: 4,
        symbol_len: 37,
        sequence_bits: 16,
        max_reordering: 8,
    }
    .validate()
    .unwrap()
}

fn source_payload(source: u64, symbol_len: usize) -> Vec<u8> {
    (0..symbol_len)
        .map(|offset| {
            source
                .wrapping_mul(31)
                .wrapping_add((offset as u64).wrapping_mul(17))
                .wrapping_add(source ^ ((offset as u64).rotate_left(3))) as u8
        })
        .collect()
}

fn cauchy_fingerprint(config: &ValidatedConfig, max_source: u64, max_serial: u64) -> u64 {
    let allocator = CauchyAllocator::new(config);
    let mut hash = Fnv64::new();
    for source in 0..max_source {
        hash.write_bytes(&[allocator.source_identifier(source).to_raw()]);
    }
    for serial in 0..max_serial {
        hash.write_bytes(&[allocator.repair_identifier(serial).to_raw()]);
    }
    for source in 0..max_source {
        for serial in 0..max_serial {
            hash.write_bytes(&[allocator.coefficient(source, serial).to_raw()]);
        }
    }
    hash.finish()
}

fn encoder_repairs_fingerprint(config: &ValidatedConfig, source_count: u64) -> u64 {
    let mut encoder = SourceEncoder::new(config.clone());
    let mut hash = Fnv64::new();
    for source in 0..source_count {
        let payload = source_payload(source, config.symbol_len());
        let packet = encoder.push_source(&payload).unwrap();
        hash.write_u64(packet.source_sequence());
        hash.write_bytes(packet.payload());
        if encoder.repair_due() {
            let repair = encoder.generate_repair().unwrap();
            hash.write_u64(repair.endpoint());
            hash.write_u64(repair.first_source());
            hash.write_u64(repair.span() as u64);
            hash.write_bytes(repair.payload());
        }
    }
    hash.finish()
}

fn recoder_two_hop_fingerprint(config: &ValidatedConfig, source_count: u64) -> u64 {
    let mut encoder = SourceEncoder::new(config.clone());
    let mut hop1 = Recoder::new(config.clone());
    let mut hop2 = Recoder::new(config.clone());
    let mut hash = Fnv64::new();

    for source in 0..source_count {
        let payload = source_payload(source, config.symbol_len());
        let systematic = encoder.push_source(&payload).unwrap();
        // Mix systematic and repair packets across two hops with deterministic drops.
        if source % 5 != 2 {
            hop1.push_systematic(&systematic).unwrap();
        }
        if encoder.repair_due() {
            let repair = encoder.generate_repair().unwrap();
            hop1.push_repair(&repair).unwrap();
            if hop1.rank() > 0 {
                let w1: Vec<Gf256> = (0..hop1.rank())
                    .map(|idx| {
                        let raw = ((source as usize * 13 + idx * 37) % 255 + 1) as u8;
                        Gf256::from_raw(raw)
                    })
                    .collect();
                let rec1 = hop1.recode(&w1).unwrap();
                let eq1 = rec1.equation();
                hash.write_u64(eq1.first_source());
                hash.write_u64(eq1.coefficients().len() as u64);
                for c in eq1.coefficients() {
                    hash.write_bytes(&[c.to_raw()]);
                }
                hash.write_bytes(eq1.payload());

                hop2.push_recoded(&rec1).unwrap();
                if hop2.rank() > 0 {
                    let w2: Vec<Gf256> = (0..hop2.rank())
                        .map(|idx| {
                            let raw = ((source as usize * 29 + idx * 53) % 255 + 1) as u8;
                            Gf256::from_raw(raw)
                        })
                        .collect();
                    let rec2 = hop2.recode(&w2).unwrap();
                    let eq2 = rec2.equation();
                    hash.write_u64(eq2.first_source());
                    hash.write_u64(eq2.coefficients().len() as u64);
                    for c in eq2.coefficients() {
                        hash.write_bytes(&[c.to_raw()]);
                    }
                    hash.write_bytes(eq2.payload());
                }
            }
        }
    }
    hash.finish()
}

#[test]
fn gf256_aes_mul_and_inv_match_russian_peasant_oracle() {
    assert_eq!(
        Gf256::from_raw(0x02).mul(Gf256::from_raw(0x80)).to_raw(),
        0x1b
    );
    assert_eq!(
        Gf256::from_raw(0x53).mul(Gf256::from_raw(0xca)).to_raw(),
        0x01
    );
    assert_eq!(Gf256::from_raw(0x02).inv().to_raw(), 0x8d);

    for a in 0u8..=255 {
        let ga = Gf256::from_raw(a);
        for b in 0u8..=255 {
            let gb = Gf256::from_raw(b);
            assert_eq!(
                ga.mul(gb).to_raw(),
                oracle_mul(a, b),
                "mul mismatch for ({a:#04x}, {b:#04x})"
            );
        }
        if a != 0 {
            let inv = ga.inv();
            assert_eq!(
                oracle_mul(a, inv.to_raw()),
                0x01,
                "inv mismatch for {a:#04x}"
            );
            assert_eq!(ga.mul(inv), Gf256::ONE);
        }
    }
}

#[test]
fn wire_fingerprints_match_baseline() {
    let default_cfg = Config::default().validate().unwrap();
    let small_cfg = small_config();

    let cauchy_default = cauchy_fingerprint(&default_cfg, 192, 192);
    let cauchy_small = cauchy_fingerprint(&small_cfg, 32, 32);
    let encoder_default = encoder_repairs_fingerprint(&default_cfg, 200);
    let encoder_small = encoder_repairs_fingerprint(&small_cfg, 40);
    let recoder_default = recoder_two_hop_fingerprint(&default_cfg, 200);
    let recoder_small = recoder_two_hop_fingerprint(&small_cfg, 40);

    println!("GOLDEN cauchy_default=0x{cauchy_default:016x}");
    println!("GOLDEN cauchy_small=0x{cauchy_small:016x}");
    println!("GOLDEN encoder_default=0x{encoder_default:016x}");
    println!("GOLDEN encoder_small=0x{encoder_small:016x}");
    println!("GOLDEN recoder_default=0x{recoder_default:016x}");
    println!("GOLDEN recoder_small=0x{recoder_small:016x}");

    // Frozen fff 0.1.1 (d138202) baseline fingerprints.
    assert_eq!(cauchy_default, 0x9dcf_92ae_c667_c6a5);
    assert_eq!(cauchy_small, 0xc143_1a82_cdc2_4325);
    assert_eq!(encoder_default, 0x4baa_5eca_3677_0ca8);
    assert_eq!(encoder_small, 0x2a04_1072_915a_932b);
    assert_eq!(recoder_default, 0xdf8e_6531_b7b1_a023);
    assert_eq!(recoder_small, 0xd0de_d379_d1bf_e592);
}
