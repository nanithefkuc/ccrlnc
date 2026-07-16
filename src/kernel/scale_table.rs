use std::sync::LazyLock;

use crate::Gf256;

/// Compact precomputed multiplication tables for one GF(256) factor.
#[derive(Clone)]
pub(super) struct ScaleTable {
    pub(super) low: [u8; 16],
    pub(super) high: [u8; 16],
}

impl ScaleTable {
    fn new(factor: Gf256) -> Self {
        let mut low = [0; 16];
        let mut high = [0; 16];
        for index in 0..16 {
            low[index] = factor.mul(Gf256::from_byte(index as u8)).to_byte();
            high[index] = factor.mul(Gf256::from_byte((index as u8) << 4)).to_byte();
        }
        Self { low, high }
    }
}

static SCALE_TABLES: LazyLock<[ScaleTable; 256]> = LazyLock::new(|| {
    core::array::from_fn(|factor| ScaleTable::new(Gf256::from_byte(factor as u8)))
});

#[inline]
pub(super) fn scale_table(factor: Gf256) -> &'static ScaleTable {
    &SCALE_TABLES[factor.to_byte() as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_table_bank_matches_field_multiplication() {
        for factor in 0..=u8::MAX {
            let factor = Gf256::from_byte(factor);
            let table = scale_table(factor);
            for nibble in 0..16 {
                assert_eq!(
                    table.low[nibble],
                    factor.mul(Gf256::from_byte(nibble as u8)).to_byte()
                );
                assert_eq!(
                    table.high[nibble],
                    factor.mul(Gf256::from_byte((nibble as u8) << 4)).to_byte()
                );
            }
        }
    }
}
