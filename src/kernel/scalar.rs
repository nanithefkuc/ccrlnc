//! Portable payload kernels and SIMD tails.

use crate::Gf256;

use super::scale_table::{ScaleTable, scale_table};

pub(super) fn xor_bytes(destination: &mut [u8], source: &[u8]) {
    for (destination, &source) in destination.iter_mut().zip(source) {
        *destination ^= source;
    }
}

pub(super) fn xor_scaled(destination: &mut [u8], table: &ScaleTable, source: &[u8]) {
    for (destination, &source) in destination.iter_mut().zip(source) {
        *destination ^= table.low[(source & 0x0f) as usize] ^ table.high[(source >> 4) as usize];
    }
}

pub(super) fn xor_scaled_many(destination: &mut [u8], sources: &[(Gf256, &[u8])]) {
    let mut source_index = 0;
    while source_index + 4 <= sources.len() {
        let (factor0, source0) = sources[source_index];
        let (factor1, source1) = sources[source_index + 1];
        let (factor2, source2) = sources[source_index + 2];
        let (factor3, source3) = sources[source_index + 3];
        let table0 = scale_table(factor0);
        let table1 = scale_table(factor1);
        let table2 = scale_table(factor2);
        let table3 = scale_table(factor3);
        for index in 0..destination.len() {
            let value0 = source0[index];
            let value1 = source1[index];
            let value2 = source2[index];
            let value3 = source3[index];
            destination[index] ^= table0.low[(value0 & 0x0f) as usize]
                ^ table0.high[(value0 >> 4) as usize]
                ^ table1.low[(value1 & 0x0f) as usize]
                ^ table1.high[(value1 >> 4) as usize]
                ^ table2.low[(value2 & 0x0f) as usize]
                ^ table2.high[(value2 >> 4) as usize]
                ^ table3.low[(value3 & 0x0f) as usize]
                ^ table3.high[(value3 >> 4) as usize];
        }
        source_index += 4;
    }
    for &(factor, source) in &sources[source_index..] {
        xor_scaled(destination, scale_table(factor), source);
    }
}

pub(super) fn scale(values: &mut [u8], table: &ScaleTable) {
    for value in values {
        *value = table.low[(*value & 0x0f) as usize] ^ table.high[(*value >> 4) as usize];
    }
}
