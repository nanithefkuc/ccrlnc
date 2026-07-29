//! Contiguous payload-row storage shared by basis implementations.

use crate::Gf256;

pub(crate) struct PayloadSlab {
    storage: Vec<u8>,
    row_count: usize,
    row_len: usize,
}

impl PayloadSlab {
    pub(crate) fn new(row_count: usize, row_len: usize) -> Self {
        let storage_len = row_count
            .checked_mul(row_len)
            .expect("payload slab geometry overflows");
        Self {
            storage: vec![0; storage_len],
            row_count,
            row_len,
        }
    }

    pub(crate) fn row(&self, slot: usize) -> &[u8] {
        let start = slot * self.row_len;
        &self.storage[start..start + self.row_len]
    }

    pub(crate) fn row_mut(&mut self, slot: usize) -> &mut [u8] {
        let start = slot * self.row_len;
        &mut self.storage[start..start + self.row_len]
    }

    pub(crate) fn mul_add_rows_from_slot(&mut self, source_slot: usize, coefficients: &[Gf256]) {
        assert_eq!(
            coefficients.len(),
            self.row_count,
            "one propagation coefficient is required per payload row"
        );
        assert!(
            source_slot < self.row_count,
            "source row is outside payload storage"
        );
        assert_eq!(
            coefficients[source_slot],
            Gf256::ZERO,
            "source row is also a destination"
        );

        let source_start = source_slot * self.row_len;
        let (before, source_and_after) = self.storage.split_at_mut(source_start);
        let (source, after) = source_and_after.split_at_mut(self.row_len);
        fff::ops::mul_add_scatter::<fff::Gf8>(
            before,
            self.row_len,
            &coefficients[..source_slot],
            source,
        );
        fff::ops::mul_add_scatter::<fff::Gf8>(
            after,
            self.row_len,
            &coefficients[source_slot + 1..],
            source,
        );
    }
}
