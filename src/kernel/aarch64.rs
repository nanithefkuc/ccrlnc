//! AArch64 NEON payload kernels.
#![cfg(target_arch = "aarch64")]
#![allow(unsafe_code)]

use std::arch::aarch64::*;

use crate::Gf256;

use super::{
    scalar,
    scale_table::{ScaleTable, scale_table},
};

unsafe fn xor(destination: &mut [u8], source: &[u8]) {
    let mut offset = 0;
    while offset + 16 <= destination.len() {
        let destination_vector = unsafe { vld1q_u8(destination.as_ptr().add(offset)) };
        let source_vector = unsafe { vld1q_u8(source.as_ptr().add(offset)) };
        unsafe {
            vst1q_u8(
                destination.as_mut_ptr().add(offset),
                veorq_u8(destination_vector, source_vector),
            );
        }
        offset += 16;
    }
    scalar::xor_bytes(&mut destination[offset..], &source[offset..]);
}

unsafe fn xor_scaled(destination: &mut [u8], table: &ScaleTable, source: &[u8]) {
    let low_table = unsafe { vld1q_u8(table.low.as_ptr()) };
    let high_table = unsafe { vld1q_u8(table.high.as_ptr()) };
    let mask = unsafe { vdupq_n_u8(0x0f) };
    let mut offset = 0;
    while offset + 16 <= destination.len() {
        let source_vector = unsafe { vld1q_u8(source.as_ptr().add(offset)) };
        let destination_vector = unsafe { vld1q_u8(destination.as_ptr().add(offset)) };
        let low = unsafe { vandq_u8(source_vector, mask) };
        let high = unsafe { vandq_u8(vshrq_n_u8(source_vector, 4), mask) };
        let product = unsafe { veorq_u8(vqtbl1q_u8(low_table, low), vqtbl1q_u8(high_table, high)) };
        unsafe {
            vst1q_u8(
                destination.as_mut_ptr().add(offset),
                veorq_u8(destination_vector, product),
            );
        }
        offset += 16;
    }
    scalar::xor_scaled(&mut destination[offset..], table, &source[offset..]);
}

unsafe fn xor_scaled_many(destination: &mut [u8], sources: &[(Gf256, &[u8])]) {
    let mut source_index = 0;
    while source_index + 2 <= sources.len() {
        let (factor0, source0) = sources[source_index];
        let (factor1, source1) = sources[source_index + 1];
        let table0 = scale_table(factor0);
        let table1 = scale_table(factor1);
        let low0 = unsafe { vld1q_u8(table0.low.as_ptr()) };
        let high0 = unsafe { vld1q_u8(table0.high.as_ptr()) };
        let low1 = unsafe { vld1q_u8(table1.low.as_ptr()) };
        let high1 = unsafe { vld1q_u8(table1.high.as_ptr()) };
        let mask = unsafe { vdupq_n_u8(0x0f) };
        let mut offset = 0;
        while offset + 16 <= destination.len() {
            let source0 = unsafe { vld1q_u8(source0.as_ptr().add(offset)) };
            let source1 = unsafe { vld1q_u8(source1.as_ptr().add(offset)) };
            let mut value = unsafe { vld1q_u8(destination.as_ptr().add(offset)) };
            let source0_low = unsafe { vandq_u8(source0, mask) };
            let source0_high = unsafe { vandq_u8(vshrq_n_u8(source0, 4), mask) };
            let source1_low = unsafe { vandq_u8(source1, mask) };
            let source1_high = unsafe { vandq_u8(vshrq_n_u8(source1, 4), mask) };
            value = unsafe {
                veorq_u8(
                    value,
                    veorq_u8(
                        vqtbl1q_u8(low0, source0_low),
                        vqtbl1q_u8(high0, source0_high),
                    ),
                )
            };
            value = unsafe {
                veorq_u8(
                    value,
                    veorq_u8(
                        vqtbl1q_u8(low1, source1_low),
                        vqtbl1q_u8(high1, source1_high),
                    ),
                )
            };
            unsafe { vst1q_u8(destination.as_mut_ptr().add(offset), value) };
            offset += 16;
        }
        scalar::xor_scaled(&mut destination[offset..], table0, &source0[offset..]);
        scalar::xor_scaled(&mut destination[offset..], table1, &source1[offset..]);
        source_index += 2;
    }
    for &(factor, source) in &sources[source_index..] {
        unsafe { xor_scaled(destination, scale_table(factor), source) };
    }
}

unsafe fn scale(values: &mut [u8], table: &ScaleTable) {
    let low_table = unsafe { vld1q_u8(table.low.as_ptr()) };
    let high_table = unsafe { vld1q_u8(table.high.as_ptr()) };
    let mask = unsafe { vdupq_n_u8(0x0f) };
    let mut offset = 0;
    while offset + 16 <= values.len() {
        let value = unsafe { vld1q_u8(values.as_ptr().add(offset)) };
        let low = unsafe { vandq_u8(value, mask) };
        let high = unsafe { vandq_u8(vshrq_n_u8(value, 4), mask) };
        let product = unsafe { veorq_u8(vqtbl1q_u8(low_table, low), vqtbl1q_u8(high_table, high)) };
        unsafe { vst1q_u8(values.as_mut_ptr().add(offset), product) };
        offset += 16;
    }
    scalar::scale(&mut values[offset..], table);
}

// Safe boundaries used only after generic dispatch selects the NEON plan.
pub(super) unsafe fn dispatch_xor(destination: &mut [u8], source: &[u8]) {
    // SAFETY: NEON is part of the AArch64 baseline; slices have equal lengths.
    unsafe { xor(destination, source) }
}

pub(super) unsafe fn dispatch_xor_scaled(
    destination: &mut [u8],
    table: &ScaleTable,
    source: &[u8],
) {
    // SAFETY: NEON is part of the AArch64 baseline; slices have equal lengths.
    unsafe { xor_scaled(destination, table, source) }
}

pub(super) unsafe fn dispatch_xor_scaled_many(destination: &mut [u8], sources: &[(Gf256, &[u8])]) {
    // SAFETY: NEON is part of the AArch64 baseline; all slices have equal lengths.
    unsafe { xor_scaled_many(destination, sources) }
}

pub(super) unsafe fn dispatch_scale(values: &mut [u8], table: &ScaleTable) {
    // SAFETY: NEON is part of the AArch64 baseline.
    unsafe { scale(values, table) }
}
