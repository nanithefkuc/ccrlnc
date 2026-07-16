//! x86/x86_64 SIMD payload kernels.
#![cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#![allow(unsafe_code)]

#[cfg(target_arch = "x86")]
use std::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;

use crate::Gf256;

use super::{
    scalar,
    scale_table::{ScaleTable, scale_table},
};

#[target_feature(enable = "avx2")]
unsafe fn xor_avx2(destination: &mut [u8], source: &[u8]) {
    let mut offset = 0;
    while offset + 32 <= destination.len() {
        let destination_vector =
            unsafe { _mm256_loadu_si256(destination.as_ptr().add(offset).cast::<__m256i>()) };
        let source_vector =
            unsafe { _mm256_loadu_si256(source.as_ptr().add(offset).cast::<__m256i>()) };
        unsafe {
            _mm256_storeu_si256(
                destination.as_mut_ptr().add(offset).cast::<__m256i>(),
                _mm256_xor_si256(destination_vector, source_vector),
            );
        }
        offset += 32;
    }
    unsafe { xor_sse2(&mut destination[offset..], &source[offset..]) };
}

#[target_feature(enable = "sse2")]
unsafe fn xor_sse2(destination: &mut [u8], source: &[u8]) {
    let mut offset = 0;
    while offset + 16 <= destination.len() {
        let destination_vector =
            unsafe { _mm_loadu_si128(destination.as_ptr().add(offset).cast::<__m128i>()) };
        let source_vector =
            unsafe { _mm_loadu_si128(source.as_ptr().add(offset).cast::<__m128i>()) };
        unsafe {
            _mm_storeu_si128(
                destination.as_mut_ptr().add(offset).cast::<__m128i>(),
                _mm_xor_si128(destination_vector, source_vector),
            );
        }
        offset += 16;
    }
    scalar::xor_bytes(&mut destination[offset..], &source[offset..]);
}

#[target_feature(enable = "avx2")]
unsafe fn xor_scaled_gfni(destination: &mut [u8], factor: u8, source: &[u8]) {
    let factor_vector = _mm256_set1_epi8(factor as i8);
    let mut offset = 0;
    while offset + 32 <= destination.len() {
        let source_vector =
            unsafe { _mm256_loadu_si256(source.as_ptr().add(offset).cast::<__m256i>()) };
        let destination_vector =
            unsafe { _mm256_loadu_si256(destination.as_ptr().add(offset).cast::<__m256i>()) };
        let product = unsafe { gfni_multiply(source_vector, factor_vector) };
        unsafe {
            _mm256_storeu_si256(
                destination.as_mut_ptr().add(offset).cast::<__m256i>(),
                _mm256_xor_si256(destination_vector, product),
            );
        }
        offset += 32;
    }
    scalar::xor_scaled(
        &mut destination[offset..],
        scale_table(Gf256::from_byte(factor)),
        &source[offset..],
    );
}

#[target_feature(enable = "avx2")]
unsafe fn xor_scaled_many_gfni(destination: &mut [u8], sources: &[(Gf256, &[u8])]) {
    let mut source_index = 0;
    while source_index + 4 <= sources.len() {
        let (factor0, source0) = sources[source_index];
        let (factor1, source1) = sources[source_index + 1];
        let (factor2, source2) = sources[source_index + 2];
        let (factor3, source3) = sources[source_index + 3];
        let factor0 = _mm256_set1_epi8(factor0.to_byte() as i8);
        let factor1 = _mm256_set1_epi8(factor1.to_byte() as i8);
        let factor2 = _mm256_set1_epi8(factor2.to_byte() as i8);
        let factor3 = _mm256_set1_epi8(factor3.to_byte() as i8);
        let mut offset = 0;
        while offset + 32 <= destination.len() {
            let mut value =
                unsafe { _mm256_loadu_si256(destination.as_ptr().add(offset).cast::<__m256i>()) };
            let source0 =
                unsafe { _mm256_loadu_si256(source0.as_ptr().add(offset).cast::<__m256i>()) };
            let source1 =
                unsafe { _mm256_loadu_si256(source1.as_ptr().add(offset).cast::<__m256i>()) };
            let source2 =
                unsafe { _mm256_loadu_si256(source2.as_ptr().add(offset).cast::<__m256i>()) };
            let source3 =
                unsafe { _mm256_loadu_si256(source3.as_ptr().add(offset).cast::<__m256i>()) };
            value = _mm256_xor_si256(value, unsafe { gfni_multiply(source0, factor0) });
            value = _mm256_xor_si256(value, unsafe { gfni_multiply(source1, factor1) });
            value = _mm256_xor_si256(value, unsafe { gfni_multiply(source2, factor2) });
            value = _mm256_xor_si256(value, unsafe { gfni_multiply(source3, factor3) });
            unsafe {
                _mm256_storeu_si256(
                    destination.as_mut_ptr().add(offset).cast::<__m256i>(),
                    value,
                );
            }
            offset += 32;
        }
        for &(factor, source) in &sources[source_index..source_index + 4] {
            scalar::xor_scaled(
                &mut destination[offset..],
                scale_table(factor),
                &source[offset..],
            );
        }
        source_index += 4;
    }
    for &(factor, source) in &sources[source_index..] {
        unsafe { xor_scaled_gfni(destination, factor.to_byte(), source) };
    }
}

#[target_feature(enable = "avx2")]
unsafe fn xor_scaled_many_avx2(destination: &mut [u8], sources: &[(Gf256, &[u8])]) {
    let mut source_index = 0;
    while source_index + 2 <= sources.len() {
        let (factor0, source0) = sources[source_index];
        let (factor1, source1) = sources[source_index + 1];
        let table0 = scale_table(factor0);
        let table1 = scale_table(factor1);
        let low0 = _mm256_broadcastsi128_si256(unsafe {
            _mm_loadu_si128(table0.low.as_ptr().cast::<__m128i>())
        });
        let high0 = _mm256_broadcastsi128_si256(unsafe {
            _mm_loadu_si128(table0.high.as_ptr().cast::<__m128i>())
        });
        let low1 = _mm256_broadcastsi128_si256(unsafe {
            _mm_loadu_si128(table1.low.as_ptr().cast::<__m128i>())
        });
        let high1 = _mm256_broadcastsi128_si256(unsafe {
            _mm_loadu_si128(table1.high.as_ptr().cast::<__m128i>())
        });
        let mask = _mm256_set1_epi8(0x0f);
        let mut offset = 0;
        while offset + 32 <= destination.len() {
            let source0 =
                unsafe { _mm256_loadu_si256(source0.as_ptr().add(offset).cast::<__m256i>()) };
            let source1 =
                unsafe { _mm256_loadu_si256(source1.as_ptr().add(offset).cast::<__m256i>()) };
            let mut value =
                unsafe { _mm256_loadu_si256(destination.as_ptr().add(offset).cast::<__m256i>()) };
            let source0_low = _mm256_and_si256(source0, mask);
            let source0_high = _mm256_and_si256(_mm256_srli_epi16(source0, 4), mask);
            let source1_low = _mm256_and_si256(source1, mask);
            let source1_high = _mm256_and_si256(_mm256_srli_epi16(source1, 4), mask);
            value = _mm256_xor_si256(
                value,
                _mm256_xor_si256(
                    _mm256_shuffle_epi8(low0, source0_low),
                    _mm256_shuffle_epi8(high0, source0_high),
                ),
            );
            value = _mm256_xor_si256(
                value,
                _mm256_xor_si256(
                    _mm256_shuffle_epi8(low1, source1_low),
                    _mm256_shuffle_epi8(high1, source1_high),
                ),
            );
            unsafe {
                _mm256_storeu_si256(
                    destination.as_mut_ptr().add(offset).cast::<__m256i>(),
                    value,
                );
            }
            offset += 32;
        }
        scalar::xor_scaled(&mut destination[offset..], table0, &source0[offset..]);
        scalar::xor_scaled(&mut destination[offset..], table1, &source1[offset..]);
        source_index += 2;
    }
    for &(factor, source) in &sources[source_index..] {
        unsafe { xor_scaled_avx2(destination, scale_table(factor), source) };
    }
}

#[target_feature(enable = "ssse3")]
unsafe fn xor_scaled_many_ssse3(destination: &mut [u8], sources: &[(Gf256, &[u8])]) {
    let mut source_index = 0;
    while source_index + 2 <= sources.len() {
        let (factor0, source0) = sources[source_index];
        let (factor1, source1) = sources[source_index + 1];
        let table0 = scale_table(factor0);
        let table1 = scale_table(factor1);
        let low0 = unsafe { _mm_loadu_si128(table0.low.as_ptr().cast::<__m128i>()) };
        let high0 = unsafe { _mm_loadu_si128(table0.high.as_ptr().cast::<__m128i>()) };
        let low1 = unsafe { _mm_loadu_si128(table1.low.as_ptr().cast::<__m128i>()) };
        let high1 = unsafe { _mm_loadu_si128(table1.high.as_ptr().cast::<__m128i>()) };
        let mask = _mm_set1_epi8(0x0f);
        let mut offset = 0;
        while offset + 16 <= destination.len() {
            let source0 =
                unsafe { _mm_loadu_si128(source0.as_ptr().add(offset).cast::<__m128i>()) };
            let source1 =
                unsafe { _mm_loadu_si128(source1.as_ptr().add(offset).cast::<__m128i>()) };
            let mut value =
                unsafe { _mm_loadu_si128(destination.as_ptr().add(offset).cast::<__m128i>()) };
            let source0_low = _mm_and_si128(source0, mask);
            let source0_high = _mm_and_si128(_mm_srli_epi16(source0, 4), mask);
            let source1_low = _mm_and_si128(source1, mask);
            let source1_high = _mm_and_si128(_mm_srli_epi16(source1, 4), mask);
            value = _mm_xor_si128(
                value,
                _mm_xor_si128(
                    _mm_shuffle_epi8(low0, source0_low),
                    _mm_shuffle_epi8(high0, source0_high),
                ),
            );
            value = _mm_xor_si128(
                value,
                _mm_xor_si128(
                    _mm_shuffle_epi8(low1, source1_low),
                    _mm_shuffle_epi8(high1, source1_high),
                ),
            );
            unsafe {
                _mm_storeu_si128(
                    destination.as_mut_ptr().add(offset).cast::<__m128i>(),
                    value,
                );
            }
            offset += 16;
        }
        scalar::xor_scaled(&mut destination[offset..], table0, &source0[offset..]);
        scalar::xor_scaled(&mut destination[offset..], table1, &source1[offset..]);
        source_index += 2;
    }
    for &(factor, source) in &sources[source_index..] {
        unsafe { xor_scaled_ssse3(destination, scale_table(factor), source) };
    }
}

#[target_feature(enable = "avx2")]
unsafe fn xor_scaled_many_destinations_gfni_raw(
    storage: &mut [u8],
    stride: usize,
    row_len: usize,
    destinations: &[(usize, Gf256)],
    source: *const u8,
) {
    let mut destination_index = 0;
    while destination_index + 4 <= destinations.len() {
        let (slot0, factor0) = destinations[destination_index];
        let (slot1, factor1) = destinations[destination_index + 1];
        let (slot2, factor2) = destinations[destination_index + 2];
        let (slot3, factor3) = destinations[destination_index + 3];
        let factor0 = _mm256_set1_epi8(factor0.to_byte() as i8);
        let factor1 = _mm256_set1_epi8(factor1.to_byte() as i8);
        let factor2 = _mm256_set1_epi8(factor2.to_byte() as i8);
        let factor3 = _mm256_set1_epi8(factor3.to_byte() as i8);
        let start0 = slot0 * stride;
        let start1 = slot1 * stride;
        let start2 = slot2 * stride;
        let start3 = slot3 * stride;
        let mut offset = 0;
        while offset + 32 <= row_len {
            let source_vector = unsafe { _mm256_loadu_si256(source.add(offset).cast::<__m256i>()) };
            let destination0 = unsafe {
                _mm256_loadu_si256(storage.as_ptr().add(start0 + offset).cast::<__m256i>())
            };
            let destination1 = unsafe {
                _mm256_loadu_si256(storage.as_ptr().add(start1 + offset).cast::<__m256i>())
            };
            let destination2 = unsafe {
                _mm256_loadu_si256(storage.as_ptr().add(start2 + offset).cast::<__m256i>())
            };
            let destination3 = unsafe {
                _mm256_loadu_si256(storage.as_ptr().add(start3 + offset).cast::<__m256i>())
            };
            unsafe {
                _mm256_storeu_si256(
                    storage.as_mut_ptr().add(start0 + offset).cast::<__m256i>(),
                    _mm256_xor_si256(destination0, gfni_multiply(source_vector, factor0)),
                );
                _mm256_storeu_si256(
                    storage.as_mut_ptr().add(start1 + offset).cast::<__m256i>(),
                    _mm256_xor_si256(destination1, gfni_multiply(source_vector, factor1)),
                );
                _mm256_storeu_si256(
                    storage.as_mut_ptr().add(start2 + offset).cast::<__m256i>(),
                    _mm256_xor_si256(destination2, gfni_multiply(source_vector, factor2)),
                );
                _mm256_storeu_si256(
                    storage.as_mut_ptr().add(start3 + offset).cast::<__m256i>(),
                    _mm256_xor_si256(destination3, gfni_multiply(source_vector, factor3)),
                );
            }
            offset += 32;
        }
        for &(slot, factor) in &destinations[destination_index..destination_index + 4] {
            let start = slot * stride;
            let source_tail = unsafe {
                core::slice::from_raw_parts(source.add(offset), row_len.saturating_sub(offset))
            };
            scalar::xor_scaled(
                &mut storage[start + offset..start + row_len],
                scale_table(factor),
                source_tail,
            );
        }
        destination_index += 4;
    }
    for &(slot, factor) in &destinations[destination_index..] {
        let start = slot * stride;
        let source = unsafe { core::slice::from_raw_parts(source, row_len) };
        unsafe {
            xor_scaled_gfni(
                &mut storage[start..start + row_len],
                factor.to_byte(),
                source,
            )
        };
    }
}

#[target_feature(enable = "avx2")]
unsafe fn scale_gfni(values: &mut [u8], factor: u8) {
    let factor_vector = _mm256_set1_epi8(factor as i8);
    let mut offset = 0;
    while offset + 32 <= values.len() {
        let value = unsafe { _mm256_loadu_si256(values.as_ptr().add(offset).cast::<__m256i>()) };
        unsafe {
            _mm256_storeu_si256(
                values.as_mut_ptr().add(offset).cast::<__m256i>(),
                gfni_multiply(value, factor_vector),
            );
        }
        offset += 32;
    }
    scalar::scale(&mut values[offset..], scale_table(Gf256::from_byte(factor)));
}

#[target_feature(enable = "avx2")]
unsafe fn gfni_multiply(lhs: __m256i, rhs: __m256i) -> __m256i {
    let product;
    // The GFNI intrinsic was stabilized after the crate's Rust 1.85 MSRV.
    // Runtime dispatch still verifies GFNI before reaching this instruction.
    unsafe {
        core::arch::asm!(
            "vgf2p8mulb {product}, {lhs}, {rhs}",
            product = out(ymm_reg) product,
            lhs = in(ymm_reg) lhs,
            rhs = in(ymm_reg) rhs,
            options(pure, nomem, nostack),
        );
    }
    product
}

#[target_feature(enable = "avx2")]
unsafe fn xor_scaled_avx2(destination: &mut [u8], table: &ScaleTable, source: &[u8]) {
    let low128 = unsafe { _mm_loadu_si128(table.low.as_ptr().cast::<__m128i>()) };
    let high128 = unsafe { _mm_loadu_si128(table.high.as_ptr().cast::<__m128i>()) };
    let low_table = _mm256_broadcastsi128_si256(low128);
    let high_table = _mm256_broadcastsi128_si256(high128);
    let mask = _mm256_set1_epi8(0x0f);
    let mut offset = 0;
    while offset + 32 <= destination.len() {
        let source_vector =
            unsafe { _mm256_loadu_si256(source.as_ptr().add(offset).cast::<__m256i>()) };
        let destination_vector =
            unsafe { _mm256_loadu_si256(destination.as_ptr().add(offset).cast::<__m256i>()) };
        let low = _mm256_and_si256(source_vector, mask);
        let high = _mm256_and_si256(_mm256_srli_epi16(source_vector, 4), mask);
        let product = _mm256_xor_si256(
            _mm256_shuffle_epi8(low_table, low),
            _mm256_shuffle_epi8(high_table, high),
        );
        unsafe {
            _mm256_storeu_si256(
                destination.as_mut_ptr().add(offset).cast::<__m256i>(),
                _mm256_xor_si256(destination_vector, product),
            );
        }
        offset += 32;
    }
    unsafe { xor_scaled_ssse3(&mut destination[offset..], table, &source[offset..]) };
}

#[target_feature(enable = "ssse3")]
unsafe fn xor_scaled_ssse3(destination: &mut [u8], table: &ScaleTable, source: &[u8]) {
    let low_table = unsafe { _mm_loadu_si128(table.low.as_ptr().cast::<__m128i>()) };
    let high_table = unsafe { _mm_loadu_si128(table.high.as_ptr().cast::<__m128i>()) };
    let mask = _mm_set1_epi8(0x0f);
    let mut offset = 0;
    while offset + 16 <= destination.len() {
        let source_vector =
            unsafe { _mm_loadu_si128(source.as_ptr().add(offset).cast::<__m128i>()) };
        let destination_vector =
            unsafe { _mm_loadu_si128(destination.as_ptr().add(offset).cast::<__m128i>()) };
        let low = _mm_and_si128(source_vector, mask);
        let high = _mm_and_si128(_mm_srli_epi16(source_vector, 4), mask);
        let product = _mm_xor_si128(
            _mm_shuffle_epi8(low_table, low),
            _mm_shuffle_epi8(high_table, high),
        );
        unsafe {
            _mm_storeu_si128(
                destination.as_mut_ptr().add(offset).cast::<__m128i>(),
                _mm_xor_si128(destination_vector, product),
            );
        }
        offset += 16;
    }
    scalar::xor_scaled(&mut destination[offset..], table, &source[offset..]);
}

#[target_feature(enable = "avx2")]
unsafe fn scale_avx2(values: &mut [u8], table: &ScaleTable) {
    let low128 = unsafe { _mm_loadu_si128(table.low.as_ptr().cast::<__m128i>()) };
    let high128 = unsafe { _mm_loadu_si128(table.high.as_ptr().cast::<__m128i>()) };
    let low_table = _mm256_broadcastsi128_si256(low128);
    let high_table = _mm256_broadcastsi128_si256(high128);
    let mask = _mm256_set1_epi8(0x0f);
    let mut offset = 0;
    while offset + 32 <= values.len() {
        let value = unsafe { _mm256_loadu_si256(values.as_ptr().add(offset).cast::<__m256i>()) };
        let low = _mm256_and_si256(value, mask);
        let high = _mm256_and_si256(_mm256_srli_epi16(value, 4), mask);
        let product = _mm256_xor_si256(
            _mm256_shuffle_epi8(low_table, low),
            _mm256_shuffle_epi8(high_table, high),
        );
        unsafe {
            _mm256_storeu_si256(values.as_mut_ptr().add(offset).cast::<__m256i>(), product);
        }
        offset += 32;
    }
    unsafe { scale_ssse3(&mut values[offset..], table) };
}

#[target_feature(enable = "ssse3")]
unsafe fn scale_ssse3(values: &mut [u8], table: &ScaleTable) {
    let low_table = unsafe { _mm_loadu_si128(table.low.as_ptr().cast::<__m128i>()) };
    let high_table = unsafe { _mm_loadu_si128(table.high.as_ptr().cast::<__m128i>()) };
    let mask = _mm_set1_epi8(0x0f);
    let mut offset = 0;
    while offset + 16 <= values.len() {
        let value = unsafe { _mm_loadu_si128(values.as_ptr().add(offset).cast::<__m128i>()) };
        let low = _mm_and_si128(value, mask);
        let high = _mm_and_si128(_mm_srli_epi16(value, 4), mask);
        let product = _mm_xor_si128(
            _mm_shuffle_epi8(low_table, low),
            _mm_shuffle_epi8(high_table, high),
        );
        unsafe {
            _mm_storeu_si128(values.as_mut_ptr().add(offset).cast::<__m128i>(), product);
        }
        offset += 16;
    }
    scalar::scale(&mut values[offset..], table);
}

// Safe boundaries used only after generic runtime dispatch selects the matching plan.
pub(super) unsafe fn dispatch_xor_avx2(destination: &mut [u8], source: &[u8]) {
    // SAFETY: Runtime dispatch selected AVX2 and validated equal-length slices.
    unsafe { xor_avx2(destination, source) }
}

pub(super) unsafe fn dispatch_xor_sse2(destination: &mut [u8], source: &[u8]) {
    // SAFETY: Runtime dispatch selected SSSE3, which implies SSE2.
    unsafe { xor_sse2(destination, source) }
}

pub(super) unsafe fn dispatch_xor_scaled_gfni(destination: &mut [u8], factor: u8, source: &[u8]) {
    // SAFETY: Runtime dispatch selected AVX2+GFNI and validated equal-length slices.
    unsafe { xor_scaled_gfni(destination, factor, source) }
}

pub(super) unsafe fn dispatch_xor_scaled_many_gfni(
    destination: &mut [u8],
    sources: &[(Gf256, &[u8])],
) {
    // SAFETY: Runtime dispatch selected AVX2+GFNI and validated all slice lengths.
    unsafe { xor_scaled_many_gfni(destination, sources) }
}

pub(super) unsafe fn dispatch_xor_scaled_many_avx2(
    destination: &mut [u8],
    sources: &[(Gf256, &[u8])],
) {
    // SAFETY: Runtime dispatch selected AVX2 and validated all slice lengths.
    unsafe { xor_scaled_many_avx2(destination, sources) }
}

pub(super) unsafe fn dispatch_xor_scaled_many_ssse3(
    destination: &mut [u8],
    sources: &[(Gf256, &[u8])],
) {
    // SAFETY: Runtime dispatch selected SSSE3 and validated all slice lengths.
    unsafe { xor_scaled_many_ssse3(destination, sources) }
}

#[cfg(test)]
pub(super) unsafe fn dispatch_xor_scaled_many_destinations_gfni(
    storage: &mut [u8],
    stride: usize,
    row_len: usize,
    destinations: &[(usize, Gf256)],
    source: &[u8],
) {
    // SAFETY: Runtime dispatch selected AVX2+GFNI and validated all row bounds.
    unsafe {
        xor_scaled_many_destinations_gfni_raw(
            storage,
            stride,
            row_len,
            destinations,
            source.as_ptr(),
        )
    }
}

pub(super) unsafe fn dispatch_xor_scaled_many_destinations_gfni_in_place(
    storage: &mut [u8],
    stride: usize,
    row_len: usize,
    destinations: &[(usize, Gf256)],
    source_start: usize,
) {
    let source = unsafe { storage.as_ptr().add(source_start) };
    // SAFETY: Runtime dispatch selected AVX2+GFNI. The caller validated that
    // the source and every destination are distinct in-bounds rows.
    unsafe { xor_scaled_many_destinations_gfni_raw(storage, stride, row_len, destinations, source) }
}

pub(super) unsafe fn dispatch_xor_scaled_avx2(
    destination: &mut [u8],
    table: &ScaleTable,
    source: &[u8],
) {
    // SAFETY: Runtime dispatch selected AVX2 and validated equal-length slices.
    unsafe { xor_scaled_avx2(destination, table, source) }
}

pub(super) unsafe fn dispatch_xor_scaled_ssse3(
    destination: &mut [u8],
    table: &ScaleTable,
    source: &[u8],
) {
    // SAFETY: Runtime dispatch selected SSSE3 and validated equal-length slices.
    unsafe { xor_scaled_ssse3(destination, table, source) }
}

pub(super) unsafe fn dispatch_scale_gfni(values: &mut [u8], factor: u8) {
    // SAFETY: Runtime dispatch selected AVX2+GFNI.
    unsafe { scale_gfni(values, factor) }
}

pub(super) unsafe fn dispatch_scale_avx2(values: &mut [u8], table: &ScaleTable) {
    // SAFETY: Runtime dispatch selected AVX2.
    unsafe { scale_avx2(values, table) }
}

pub(super) unsafe fn dispatch_scale_ssse3(values: &mut [u8], table: &ScaleTable) {
    // SAFETY: Runtime dispatch selected SSSE3.
    unsafe { scale_ssse3(values, table) }
}
