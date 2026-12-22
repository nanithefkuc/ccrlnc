//! On-demand sliding-window source encoder.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use fgf::{Elem, ops};

use crate::algebra::Gf8;
use crate::protocol::MAX_DECODING_WINDOW;
use crate::{CauchyAllocator, EncodeError, SourceRepairPacket, SystematicPacket, ValidatedConfig};

/// Retains a finite source window in a flat circular slab and generates
/// scheduled repairs on demand.
pub struct SourceEncoder {
    config: ValidatedConfig,
    cauchy: CauchyAllocator,
    slab: Vec<u8>,
    capacity: usize,
    symbol_len: usize,
    head: usize,
    len: usize,
    next_source: u64,
    sources_since_repair: usize,
}

impl fmt::Debug for SourceEncoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceEncoder")
            .field("next_source", &self.next_source)
            .field("retained_sources", &self.len)
            .field("sources_since_repair", &self.sources_since_repair)
            .field("encoding_window", &self.capacity)
            .field("symbol_len", &self.symbol_len)
            .finish_non_exhaustive()
    }
}

impl SourceEncoder {
    /// Construct an empty source encoder beginning at source sequence zero.
    pub fn new(config: ValidatedConfig) -> Self {
        let cauchy = CauchyAllocator::new(&config);
        let capacity = config.encoding_window();
        let symbol_len = config.symbol_len();
        let slab_len = capacity
            .checked_mul(symbol_len)
            .expect("validated encoder slab geometry fits in usize");
        Self {
            config,
            cauchy,
            slab: vec![0u8; slab_len],
            capacity,
            symbol_len,
            head: 0,
            len: 0,
            next_source: 0,
            sources_since_repair: 0,
        }
    }

    /// Validated coding configuration.
    pub const fn config(&self) -> &ValidatedConfig {
        &self.config
    }

    /// Sequence number that will be assigned to the next source packet.
    pub const fn next_source_sequence(&self) -> u64 {
        self.next_source
    }

    /// Number of source symbols currently retained for repair generation.
    pub const fn retained_sources(&self) -> usize {
        self.len
    }

    /// Whether the configured schedule requires a repair before another source.
    pub fn repair_due(&self) -> bool {
        self.sources_since_repair == self.config.source_packets_per_repair()
    }

    /// Retain the next source payload without allocating and return its
    /// assigned sequence number.
    pub fn push_source_raw(&mut self, payload: &[u8]) -> Result<u64, EncodeError> {
        if self.repair_due() {
            return Err(EncodeError::RepairPending {
                endpoint: self.next_source - 1,
            });
        }
        if payload.len() != self.symbol_len {
            return Err(EncodeError::WrongPayloadLength {
                expected: self.symbol_len,
                actual: payload.len(),
            });
        }
        let assigned = self.next_source;
        let following_source = assigned
            .checked_add(1)
            .ok_or(EncodeError::SequenceExhausted)?;

        let slot = if self.len < self.capacity {
            let slot = (self.head + self.len) % self.capacity;
            self.len += 1;
            slot
        } else {
            let slot = self.head;
            self.head = (self.head + 1) % self.capacity;
            slot
        };
        let start = slot * self.symbol_len;
        self.slab[start..start + self.symbol_len].copy_from_slice(payload);

        self.next_source = following_source;
        self.sources_since_repair += 1;
        Ok(assigned)
    }

    /// Retain and emit the next systematic source packet.
    pub fn push_source(&mut self, payload: &[u8]) -> Result<SystematicPacket, EncodeError> {
        let sequence = self.push_source_raw(payload)?;
        let shared: Arc<[u8]> = Arc::from(payload);
        Ok(
            SystematicPacket::from_shared(&self.config, sequence, shared)
                .expect("encoder validates systematic packet payload"),
        )
    }

    /// Compute the currently scheduled source repair directly into `out`
    /// without allocating, returning the repair endpoint sequence number.
    pub fn generate_repair_into(&mut self, out: &mut [u8]) -> Result<u64, EncodeError> {
        if !self.repair_due() {
            return Err(EncodeError::RepairNotDue);
        }
        if out.len() != self.symbol_len {
            return Err(EncodeError::WrongPayloadLength {
                expected: self.symbol_len,
                actual: out.len(),
            });
        }
        let endpoint = self.next_source - 1;
        let repair_serial = (self.next_source / self.config.source_packets_per_repair() as u64) - 1;
        let repair_identifier = self.cauchy.repair_identifier(repair_serial);
        let first_source = self.next_source - self.len as u64;

        let mut coefficients = [Elem::<Gf8>::ZERO; MAX_DECODING_WINDOW];
        let mut sources = [&[][..]; MAX_DECODING_WINDOW];
        for index in 0..self.len {
            let slot = (self.head + index) % self.capacity;
            let start = slot * self.symbol_len;
            coefficients[index] = self
                .cauchy
                .coefficient_with_repair_identifier(first_source + index as u64, repair_identifier)
                .inner();
            sources[index] = &self.slab[start..start + self.symbol_len];
        }
        ops::mul_into_gather::<Gf8>(out, &coefficients[..self.len], &sources[..self.len]);
        self.sources_since_repair = 0;
        Ok(endpoint)
    }

    /// Compute and emit the currently scheduled source repair.
    pub fn generate_repair(&mut self) -> Result<SourceRepairPacket, EncodeError> {
        if !self.repair_due() {
            return Err(EncodeError::RepairNotDue);
        }
        let mut payload = vec![0u8; self.symbol_len];
        let endpoint = self.generate_repair_into(&mut payload)?;
        Ok(SourceRepairPacket::new(&self.config, endpoint, payload)
            .expect("encoder endpoint and payload follow validated schedule"))
    }
}
