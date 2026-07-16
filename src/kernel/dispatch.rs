#![allow(unsafe_code)]

use std::sync::LazyLock;

use crate::Gf256;

#[cfg(target_arch = "aarch64")]
use super::aarch64;
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use super::x86;
use super::{scalar, scale_table::scale_table};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code)] // Architecture-selected variants are not built on every host.
enum Backend {
    Gfni,
    Avx2,
    Ssse3,
    Neon,
    Scalar,
}

impl Backend {
    fn detect() -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            if std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("gfni") {
                return Self::Gfni;
            }
            if std::is_x86_feature_detected!("avx2") {
                return Self::Avx2;
            }
            if std::is_x86_feature_detected!("ssse3") {
                return Self::Ssse3;
            }
            Self::Scalar
        }
        #[cfg(target_arch = "aarch64")]
        {
            Self::Neon
        }
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")))]
        {
            Self::Scalar
        }
    }

    #[cfg(test)]
    fn available(self) -> bool {
        match self {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            Self::Gfni => {
                std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("gfni")
            }
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            Self::Gfni => false,
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            Self::Avx2 => std::is_x86_feature_detected!("avx2"),
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            Self::Avx2 => false,
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            Self::Ssse3 => std::is_x86_feature_detected!("ssse3"),
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            Self::Ssse3 => false,
            Self::Neon => cfg!(target_arch = "aarch64"),
            Self::Scalar => true,
        }
    }
}

static BACKEND: LazyLock<Backend> = LazyLock::new(Backend::detect);

/// `destination <- destination XOR factor * source` over GF(256).
pub(crate) fn xor_scaled(destination: &mut [u8], factor: Gf256, source: &[u8]) {
    xor_scaled_with_backend(destination, factor, source, *BACKEND);
}

/// `destination <- destination XOR factor * source` for coefficient rows.
pub(crate) fn xor_scaled_coefficients(destination: &mut [Gf256], factor: Gf256, source: &[Gf256]) {
    xor_scaled_coefficients_with_backend(destination, factor, source, *BACKEND);
}

/// Apply several scaled sources to one destination.
pub(crate) fn xor_scaled_many(destination: &mut [u8], sources: &[(Gf256, &[u8])]) {
    xor_scaled_many_with_backend(destination, sources, *BACKEND);
}

/// Apply one source row to several distinct rows in the same strided storage.
pub(crate) fn xor_scaled_many_destinations_in_place(
    storage: &mut [u8],
    stride: usize,
    row_len: usize,
    destinations: &[(usize, Gf256)],
    source_slot: usize,
) {
    validate_strided_rows(storage, stride, row_len, destinations);
    let source_start = source_slot
        .checked_mul(stride)
        .expect("source row offset overflow");
    assert!(
        source_start + row_len <= storage.len(),
        "source row is outside storage"
    );
    assert!(
        destinations.iter().all(|&(slot, _)| slot != source_slot),
        "source row is also a destination"
    );

    if *BACKEND == Backend::Gfni {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            // SAFETY: runtime detection selected AVX2+GFNI; row bounds and
            // source/destination disjointness were validated above.
            unsafe {
                x86::dispatch_xor_scaled_many_destinations_gfni_in_place(
                    storage,
                    stride,
                    row_len,
                    destinations,
                    source_start,
                );
            }
            return;
        }
    }

    let storage_pointer = storage.as_mut_ptr();
    for &(slot, factor) in destinations {
        let destination_start = slot * stride;
        // SAFETY: Bounds and distinct slots were checked above. Each temporary
        // source/destination pair is disjoint and scoped to this iteration.
        let (destination, source) = unsafe {
            (
                core::slice::from_raw_parts_mut(storage_pointer.add(destination_start), row_len),
                core::slice::from_raw_parts(storage_pointer.add(source_start), row_len),
            )
        };
        xor_scaled_with_backend(destination, factor, source, *BACKEND);
    }
}

/// `values <- factor * values` over GF(256).
pub(crate) fn scale(values: &mut [u8], factor: Gf256) {
    scale_with_backend(values, factor, *BACKEND);
}

fn xor_with_backend(destination: &mut [u8], source: &[u8], backend: Backend) {
    assert_eq!(destination.len(), source.len(), "XOR length mismatch");
    match backend {
        Backend::Gfni | Backend::Avx2 => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: runtime detection selected AVX2; lengths were checked above.
            unsafe {
                x86::dispatch_xor_avx2(destination, source)
            };
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            scalar::xor_bytes(destination, source);
        }
        Backend::Ssse3 => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: runtime detection selected SSSE3, which includes SSE2.
            unsafe {
                x86::dispatch_xor_sse2(destination, source)
            };
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            scalar::xor_bytes(destination, source);
        }
        Backend::Neon => {
            #[cfg(target_arch = "aarch64")]
            // SAFETY: NEON is part of the AArch64 baseline; lengths were checked above.
            unsafe {
                aarch64::dispatch_xor(destination, source)
            };
            #[cfg(not(target_arch = "aarch64"))]
            scalar::xor_bytes(destination, source);
        }
        Backend::Scalar => scalar::xor_bytes(destination, source),
    }
}

fn xor_scaled_with_backend(destination: &mut [u8], factor: Gf256, source: &[u8], backend: Backend) {
    assert_eq!(destination.len(), source.len(), "AXPY length mismatch");
    if factor == Gf256::ZERO {
        return;
    }
    if factor == Gf256::ONE {
        xor_with_backend(destination, source, backend);
        return;
    }
    let table = scale_table(factor);
    match backend {
        Backend::Gfni => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: runtime detection selected AVX2+GFNI; lengths were checked above.
            unsafe {
                x86::dispatch_xor_scaled_gfni(destination, factor.to_byte(), source)
            };
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            scalar::xor_scaled(destination, table, source);
        }
        Backend::Avx2 => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: runtime detection selected AVX2; lengths were checked above.
            unsafe {
                x86::dispatch_xor_scaled_avx2(destination, table, source)
            };
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            scalar::xor_scaled(destination, table, source);
        }
        Backend::Ssse3 => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: runtime detection selected SSSE3; lengths were checked above.
            unsafe {
                x86::dispatch_xor_scaled_ssse3(destination, table, source)
            };
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            scalar::xor_scaled(destination, table, source);
        }
        Backend::Neon => {
            #[cfg(target_arch = "aarch64")]
            // SAFETY: NEON is part of the AArch64 baseline; lengths were checked above.
            unsafe {
                aarch64::dispatch_xor_scaled(destination, table, source)
            };
            #[cfg(not(target_arch = "aarch64"))]
            scalar::xor_scaled(destination, table, source);
        }
        Backend::Scalar => scalar::xor_scaled(destination, table, source),
    }
}

fn xor_scaled_coefficients_with_backend(
    destination: &mut [Gf256],
    factor: Gf256,
    source: &[Gf256],
    backend: Backend,
) {
    assert_eq!(
        destination.len(),
        source.len(),
        "coefficient AXPY length mismatch"
    );
    // SAFETY: Gf256 is repr(transparent) over u8, so it has identical size,
    // alignment, and valid byte representations. The converted slices retain
    // the original lifetimes and exclusivity.
    let destination = unsafe {
        core::slice::from_raw_parts_mut(destination.as_mut_ptr().cast::<u8>(), destination.len())
    };
    let source = unsafe { core::slice::from_raw_parts(source.as_ptr().cast::<u8>(), source.len()) };
    xor_scaled_with_backend(destination, factor, source, backend);
}

fn xor_scaled_many_with_backend(
    destination: &mut [u8],
    sources: &[(Gf256, &[u8])],
    backend: Backend,
) {
    for (_, source) in sources {
        assert_eq!(destination.len(), source.len(), "AXPY length mismatch");
    }
    match backend {
        Backend::Gfni => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: runtime detection selected AVX2+GFNI; all lengths were checked above.
            unsafe {
                x86::dispatch_xor_scaled_many_gfni(destination, sources)
            };
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            xor_scaled_many_individually(destination, sources, backend);
        }
        Backend::Avx2 => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: runtime detection selected AVX2; all lengths were checked above.
            unsafe {
                x86::dispatch_xor_scaled_many_avx2(destination, sources)
            };
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            xor_scaled_many_individually(destination, sources, backend);
        }
        Backend::Ssse3 => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: runtime detection selected SSSE3; all lengths were checked above.
            unsafe {
                x86::dispatch_xor_scaled_many_ssse3(destination, sources)
            };
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            xor_scaled_many_individually(destination, sources, backend);
        }
        Backend::Neon => {
            #[cfg(target_arch = "aarch64")]
            // SAFETY: NEON is part of the AArch64 baseline; all lengths were checked above.
            unsafe {
                aarch64::dispatch_xor_scaled_many(destination, sources)
            };
            #[cfg(not(target_arch = "aarch64"))]
            xor_scaled_many_individually(destination, sources, backend);
        }
        Backend::Scalar => scalar::xor_scaled_many(destination, sources),
    }
}

fn xor_scaled_many_individually(
    destination: &mut [u8],
    sources: &[(Gf256, &[u8])],
    backend: Backend,
) {
    for &(factor, source) in sources {
        xor_scaled_with_backend(destination, factor, source, backend);
    }
}

#[cfg(test)]
fn xor_scaled_many_destinations_with_backend(
    storage: &mut [u8],
    stride: usize,
    row_len: usize,
    destinations: &[(usize, Gf256)],
    source: &[u8],
    backend: Backend,
) {
    assert_eq!(row_len, source.len(), "AXPY length mismatch");
    validate_strided_rows(storage, stride, row_len, destinations);
    if backend == Backend::Gfni {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            // SAFETY: test input validation established in-bounds destination rows,
            // and this backend is selected only when AVX2+GFNI are available.
            unsafe {
                x86::dispatch_xor_scaled_many_destinations_gfni(
                    storage,
                    stride,
                    row_len,
                    destinations,
                    source,
                );
            }
            return;
        }
    }
    for &(slot, factor) in destinations {
        let start = slot * stride;
        xor_scaled_with_backend(
            &mut storage[start..start + row_len],
            factor,
            source,
            backend,
        );
    }
}

fn validate_strided_rows(
    storage: &[u8],
    stride: usize,
    row_len: usize,
    destinations: &[(usize, Gf256)],
) {
    assert!(stride >= row_len, "row stride is shorter than row length");
    for &(slot, _) in destinations {
        assert!(
            slot.checked_mul(stride)
                .and_then(|start| start.checked_add(row_len))
                .is_some_and(|end| end <= storage.len()),
            "destination row is outside storage"
        );
    }
}

fn scale_with_backend(values: &mut [u8], factor: Gf256, backend: Backend) {
    if factor == Gf256::ZERO {
        values.fill(0);
        return;
    }
    if factor == Gf256::ONE {
        return;
    }
    let table = scale_table(factor);
    match backend {
        Backend::Gfni => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: runtime detection selected AVX2+GFNI.
            unsafe {
                x86::dispatch_scale_gfni(values, factor.to_byte())
            };
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            scalar::scale(values, table);
        }
        Backend::Avx2 => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: runtime detection selected AVX2.
            unsafe {
                x86::dispatch_scale_avx2(values, table)
            };
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            scalar::scale(values, table);
        }
        Backend::Ssse3 => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: runtime detection selected SSSE3.
            unsafe {
                x86::dispatch_scale_ssse3(values, table)
            };
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            scalar::scale(values, table);
        }
        Backend::Neon => {
            #[cfg(target_arch = "aarch64")]
            // SAFETY: NEON is part of the AArch64 baseline.
            unsafe {
                aarch64::dispatch_scale(values, table)
            };
            #[cfg(not(target_arch = "aarch64"))]
            scalar::scale(values, table);
        }
        Backend::Scalar => scalar::scale(values, table),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENGTHS: &[usize] = &[
        0, 1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 255, 1200, 1400, 1500,
    ];
    const COEFFICIENT_LENGTHS: &[usize] = &[0, 1, 7, 15, 16, 17, 31, 32, 33, 64, 96, 128];
    const BACKENDS: &[Backend] = &[
        Backend::Scalar,
        Backend::Ssse3,
        Backend::Avx2,
        Backend::Gfni,
        Backend::Neon,
    ];

    fn bytes(length: usize, salt: u8) -> Vec<u8> {
        (0..length)
            .map(|index| (index as u8).wrapping_mul(29).wrapping_add(salt))
            .collect()
    }

    #[test]
    fn every_available_backend_matches_scalar_axpy() {
        for &backend in BACKENDS.iter().filter(|backend| backend.available()) {
            for &length in LENGTHS {
                let source = bytes(length, 17);
                for factor in 0..=u8::MAX {
                    let mut expected = bytes(length, 91);
                    let mut actual = expected.clone();
                    xor_scaled_with_backend(
                        &mut expected,
                        Gf256::from_byte(factor),
                        &source,
                        Backend::Scalar,
                    );
                    xor_scaled_with_backend(
                        &mut actual,
                        Gf256::from_byte(factor),
                        &source,
                        backend,
                    );
                    assert_eq!(
                        actual, expected,
                        "backend={backend:?}, len={length}, factor={factor}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_available_backend_matches_scalar_scale_and_xor() {
        for &backend in BACKENDS.iter().filter(|backend| backend.available()) {
            for &length in LENGTHS {
                let source = bytes(length, 43);
                let mut expected_xor = bytes(length, 7);
                let mut actual_xor = expected_xor.clone();
                xor_with_backend(&mut expected_xor, &source, Backend::Scalar);
                xor_with_backend(&mut actual_xor, &source, backend);
                assert_eq!(
                    actual_xor, expected_xor,
                    "backend={backend:?}, len={length}"
                );

                for factor in 0..=u8::MAX {
                    let mut expected = source.clone();
                    let mut actual = source.clone();
                    scale_with_backend(&mut expected, Gf256::from_byte(factor), Backend::Scalar);
                    scale_with_backend(&mut actual, Gf256::from_byte(factor), backend);
                    assert_eq!(
                        actual, expected,
                        "backend={backend:?}, len={length}, factor={factor}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_available_backend_matches_coefficient_reference() {
        for &backend in BACKENDS.iter().filter(|backend| backend.available()) {
            for &length in COEFFICIENT_LENGTHS {
                let source: Vec<_> = bytes(length, 43)
                    .into_iter()
                    .map(Gf256::from_byte)
                    .collect();
                for factor in 0..=u8::MAX {
                    let factor = Gf256::from_byte(factor);
                    let mut expected: Vec<_> =
                        bytes(length, 7).into_iter().map(Gf256::from_byte).collect();
                    let mut actual = expected.clone();
                    for (destination, &source) in expected.iter_mut().zip(&source) {
                        *destination += factor.mul(source);
                    }
                    xor_scaled_coefficients_with_backend(&mut actual, factor, &source, backend);
                    assert_eq!(
                        actual, expected,
                        "backend={backend:?}, len={length}, factor={factor:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_available_backend_matches_multi_source_reference() {
        const SOURCE_COUNTS: &[usize] = &[0, 1, 2, 3, 4, 5, 7, 8, 9, 16, 17];
        const LENGTHS: &[usize] = &[0, 1, 15, 16, 31, 32, 33, 63, 64, 65, 1400];
        for &backend in BACKENDS.iter().filter(|backend| backend.available()) {
            for &length in LENGTHS {
                for &source_count in SOURCE_COUNTS {
                    let owned_sources: Vec<_> = (0..source_count)
                        .map(|index| bytes(length, (index as u8).wrapping_mul(37)))
                        .collect();
                    let sources: Vec<_> = owned_sources
                        .iter()
                        .enumerate()
                        .map(|(index, source)| {
                            let factors = [0, 1, 2, 17, 255];
                            (
                                Gf256::from_byte(factors[index % factors.len()]),
                                source.as_slice(),
                            )
                        })
                        .collect();
                    let mut expected = bytes(length, 91);
                    let mut actual = expected.clone();
                    for &(factor, source) in &sources {
                        xor_scaled_with_backend(&mut expected, factor, source, Backend::Scalar);
                    }
                    xor_scaled_many_with_backend(&mut actual, &sources, backend);
                    assert_eq!(
                        actual, expected,
                        "backend={backend:?}, len={length}, sources={source_count}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_available_backend_matches_multi_destination_reference() {
        const DESTINATION_COUNTS: &[usize] = &[0, 1, 2, 3, 4, 5, 7, 8, 9, 16, 17];
        const ROW_LENGTHS: &[usize] = &[1, 15, 16, 31, 32, 33, 63, 64, 65, 1400];
        for &backend in BACKENDS.iter().filter(|backend| backend.available()) {
            for &row_len in ROW_LENGTHS {
                let stride = row_len.next_multiple_of(64);
                let source = bytes(row_len, 43);
                for &destination_count in DESTINATION_COUNTS {
                    let row_count = destination_count * 2 + 1;
                    let destinations: Vec<_> = (0..destination_count)
                        .map(|index| {
                            let factors = [0, 1, 2, 17, 255];
                            (index * 2, Gf256::from_byte(factors[index % factors.len()]))
                        })
                        .collect();
                    let mut expected = bytes(row_count * stride, 91);
                    let mut actual = expected.clone();
                    for &(slot, factor) in &destinations {
                        let start = slot * stride;
                        xor_scaled_with_backend(
                            &mut expected[start..start + row_len],
                            factor,
                            &source,
                            Backend::Scalar,
                        );
                    }
                    xor_scaled_many_destinations_with_backend(
                        &mut actual,
                        stride,
                        row_len,
                        &destinations,
                        &source,
                        backend,
                    );
                    assert_eq!(
                        actual, expected,
                        "backend={backend:?}, len={row_len}, destinations={destination_count}"
                    );
                }
            }
        }
    }
}
