//! Periodic Standard Cauchy identifiers and coefficients.

use crate::{CodingContext, Gf256, ValidatedConfig};

/// Generates source-repair coefficients from disjoint GF(256) identifier pools.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CauchyAllocator {
    context: CodingContext,
    source_identifiers: usize,
    repair_identifiers: usize,
}

impl CauchyAllocator {
    /// Build an allocator from an already validated coding configuration.
    pub const fn new(config: &ValidatedConfig) -> Self {
        Self {
            context: config.context(),
            source_identifiers: config.source_identifier_count(),
            repair_identifiers: config.repair_identifier_count(),
        }
    }

    /// Coding context whose identifier pools this allocator represents.
    pub const fn context(&self) -> CodingContext {
        self.context
    }

    /// Return the periodic field identifier for an absolute source sequence.
    pub fn source_identifier(&self, source_sequence: u64) -> Gf256 {
        let index = source_sequence % self.source_identifiers as u64;
        Gf256::from_raw(index as u8)
    }

    /// Return the periodic field identifier for a source repair serial number.
    pub fn repair_identifier(&self, repair_serial: u64) -> Gf256 {
        let index = repair_serial % self.repair_identifiers as u64;
        Gf256::from_raw((self.source_identifiers + index as usize) as u8)
    }

    /// Return `1 / (x_i + y_r)` for a source sequence and repair serial.
    pub fn coefficient(&self, source_sequence: u64, repair_serial: u64) -> Gf256 {
        self.coefficient_with_repair_identifier(
            source_sequence,
            self.repair_identifier(repair_serial),
        )
    }

    /// Return `1 / (x_i + y_r)` given a precomputed repair identifier.
    ///
    /// Callers generating a full repair row should hoist
    /// [`Self::repair_identifier`] out of the per-source loop since it is
    /// invariant for one repair serial.
    pub fn coefficient_with_repair_identifier(
        &self,
        source_sequence: u64,
        repair_identifier: Gf256,
    ) -> Gf256 {
        let denominator = self
            .source_identifier(source_sequence)
            .add(repair_identifier);
        debug_assert_ne!(
            denominator,
            Gf256::ZERO,
            "validated Cauchy identifier pools are disjoint"
        );
        denominator.inv()
    }

    /// Number of source identifiers in the periodic pool.
    pub const fn source_identifier_count(&self) -> usize {
        self.source_identifiers
    }

    /// Number of repair identifiers in the periodic pool.
    pub const fn repair_identifier_count(&self) -> usize {
        self.repair_identifiers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, protocol::config::FIELD_SIZE};

    #[test]
    fn pools_cover_field_without_overlap() {
        let config = Config::default().validate().unwrap();
        let allocator = CauchyAllocator::new(&config);
        let mut seen = [false; FIELD_SIZE];

        for sequence in 0..allocator.source_identifier_count() as u64 {
            let id = allocator.source_identifier(sequence).to_raw() as usize;
            assert!(!seen[id]);
            seen[id] = true;
        }
        for serial in 0..allocator.repair_identifier_count() as u64 {
            let id = allocator.repair_identifier(serial).to_raw() as usize;
            assert!(!seen[id]);
            seen[id] = true;
        }
        assert!(seen.iter().all(|value| *value));
    }

    #[test]
    fn identifiers_repeat_at_their_periods() {
        let config = Config::default().validate().unwrap();
        let allocator = CauchyAllocator::new(&config);
        assert_eq!(
            allocator.source_identifier(7),
            allocator.source_identifier(7 + allocator.source_identifier_count() as u64)
        );
        assert_eq!(
            allocator.repair_identifier(11),
            allocator.repair_identifier(11 + allocator.repair_identifier_count() as u64)
        );
    }

    #[test]
    fn every_pool_pair_has_a_nonzero_cauchy_coefficient() {
        let config = Config::default().validate().unwrap();
        let allocator = CauchyAllocator::new(&config);
        for source in 0..allocator.source_identifier_count() as u64 {
            for repair in 0..allocator.repair_identifier_count() as u64 {
                let coefficient = allocator.coefficient(source, repair);
                assert_ne!(coefficient, Gf256::ZERO);
                let denominator = allocator
                    .source_identifier(source)
                    .add(allocator.repair_identifier(repair));
                assert_eq!(coefficient.mul(denominator), Gf256::ONE);
            }
        }
    }
}
