//! Scalar on-demand source encoder.

use std::collections::VecDeque;

use crate::Gf256;
use crate::{CauchyAllocator, EncodeError, SourceRepairPacket, SystematicPacket, ValidatedConfig};

/// Retains a finite source window and generates scheduled repairs on demand.
pub struct SourceEncoder {
    config: ValidatedConfig,
    cauchy: CauchyAllocator,
    sources: VecDeque<(u64, Vec<u8>)>,
    next_source: u64,
    sources_since_repair: usize,
}

impl SourceEncoder {
    /// Construct an empty source encoder beginning at source sequence zero.
    pub fn new(config: ValidatedConfig) -> Self {
        let cauchy = CauchyAllocator::new(&config);
        Self {
            config,
            cauchy,
            sources: VecDeque::new(),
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
    pub fn retained_sources(&self) -> usize {
        self.sources.len()
    }

    /// Whether the configured schedule requires a repair before another source.
    pub fn repair_due(&self) -> bool {
        self.sources_since_repair == self.config.source_packets_per_repair()
    }

    /// Retain and emit the next systematic source packet.
    pub fn push_source(&mut self, payload: &[u8]) -> Result<SystematicPacket, EncodeError> {
        if self.repair_due() {
            return Err(EncodeError::RepairPending {
                endpoint: self.next_source - 1,
            });
        }
        if payload.len() != self.config.symbol_len() {
            return Err(EncodeError::WrongPayloadLength {
                expected: self.config.symbol_len(),
                actual: payload.len(),
            });
        }
        let following_source = self
            .next_source
            .checked_add(1)
            .ok_or(EncodeError::SequenceExhausted)?;
        let owned_payload = payload.to_vec();
        let packet = SystematicPacket::new(&self.config, self.next_source, owned_payload.clone())
            .expect("encoder validates systematic packet payload");
        self.sources.push_back((self.next_source, owned_payload));
        if self.sources.len() > self.config.encoding_window() {
            self.sources.pop_front();
        }
        self.next_source = following_source;
        self.sources_since_repair += 1;
        Ok(packet)
    }

    /// Compute and emit the currently scheduled source repair.
    pub fn generate_repair(&mut self) -> Result<SourceRepairPacket, EncodeError> {
        if !self.repair_due() {
            return Err(EncodeError::RepairNotDue);
        }
        let endpoint = self.next_source - 1;
        let repair_serial = (self.next_source / self.config.source_packets_per_repair() as u64) - 1;
        let mut payload = vec![0; self.config.symbol_len()];
        let mut sources = [(Gf256::ZERO, &[][..]); crate::protocol::config::MAX_DECODING_WINDOW];
        let mut source_count = 0;
        for (source_sequence, source_payload) in &self.sources {
            let coefficient = self.cauchy.coefficient(*source_sequence, repair_serial);
            sources[source_count] = (coefficient, source_payload);
            source_count += 1;
        }
        crate::kernel::xor_scaled_many(&mut payload, &sources[..source_count]);
        self.sources_since_repair = 0;
        Ok(SourceRepairPacket::new(&self.config, endpoint, payload)
            .expect("encoder endpoint and payload follow validated schedule"))
    }
}
