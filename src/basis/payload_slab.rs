//! Cache-line-aligned strided payload storage shared by basis implementations.
#![allow(unsafe_code)]

use crate::Gf256;

const CACHE_LINE: usize = 64;

#[repr(align(64))]
struct CacheLine([u8; CACHE_LINE]);

pub(crate) struct PayloadSlab {
    storage: Vec<CacheLine>,
    stride: usize,
    symbol_len: usize,
}

impl PayloadSlab {
    pub(crate) fn new(row_count: usize, symbol_len: usize) -> Self {
        let blocks_per_row = symbol_len.div_ceil(CACHE_LINE);
        Self {
            storage: (0..row_count * blocks_per_row)
                .map(|_| CacheLine([0; CACHE_LINE]))
                .collect(),
            stride: blocks_per_row * CACHE_LINE,
            symbol_len,
        }
    }

    pub(crate) fn row(&self, slot: usize) -> &[u8] {
        let start = slot * self.stride;
        &self.bytes()[start..start + self.symbol_len]
    }

    pub(crate) fn row_mut(&mut self, slot: usize) -> &mut [u8] {
        let start = slot * self.stride;
        let symbol_len = self.symbol_len;
        &mut self.bytes_mut()[start..start + symbol_len]
    }

    pub(crate) fn xor_scaled_rows_from_slot(
        &mut self,
        source_slot: usize,
        destinations: &[(usize, Gf256)],
    ) {
        let stride = self.stride;
        let symbol_len = self.symbol_len;
        crate::kernel::xor_scaled_many_destinations_in_place(
            self.bytes_mut(),
            stride,
            symbol_len,
            destinations,
            source_slot,
        );
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: CacheLine consists solely of a 64-byte byte array.
        unsafe {
            core::slice::from_raw_parts(
                self.storage
                    .first()
                    .expect("basis storage is nonempty")
                    .0
                    .as_ptr(),
                self.storage.len() * CACHE_LINE,
            )
        }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: The mutable borrow guarantees exclusive access to the storage.
        unsafe {
            let pointer = self
                .storage
                .first_mut()
                .expect("basis storage is nonempty")
                .0
                .as_mut_ptr();
            core::slice::from_raw_parts_mut(pointer, self.storage.len() * CACHE_LINE)
        }
    }
}
