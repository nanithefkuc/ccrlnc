//! Bounded-window intermediate-node recoding.

use crate::{
    BasisError, BasisInsert, CauchyAllocator, Gf256, PacketEquation, RecodeError, RecodedPacket,
    RrefBasis, SourcePacket, SourceRepairPacket, SystematicPacket, ValidatedConfig,
};

/// Whether an incoming packet changed the recoder's innovative basis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoderInsert {
    /// The packet introduced a new absolute pivot coordinate.
    Innovative { pivot_source: u64 },
    /// The packet was already in the retained span.
    Dependent,
    /// The coding vector was dependent but its payload contradicted the basis.
    Inconsistent,
}

/// Result of processing one packet at an intermediate node.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoderUpdate {
    /// Innovation status of the incoming packet.
    pub insertion: RecoderInsert,
    /// Number of equations discarded while advancing the recoding window.
    pub evicted: usize,
    /// Basis rank after eviction and insertion.
    pub rank: usize,
}

/// An intermediate-node innovative basis constrained to `w_r` coordinates.
pub struct Recoder {
    config: ValidatedConfig,
    cauchy: CauchyAllocator,
    basis: RrefBasis,
    latest_endpoint: Option<u64>,
}

impl Recoder {
    /// Construct an empty recoder whose source stream begins at sequence zero.
    pub fn new(config: ValidatedConfig) -> Self {
        let cauchy = CauchyAllocator::new(&config);
        let basis = RrefBasis::new(0, config.recoding_window(), config.symbol_len())
            .expect("validated configuration has a representable recoding basis");
        Self {
            config,
            cauchy,
            basis,
            latest_endpoint: None,
        }
    }

    /// Validated coding configuration.
    pub const fn config(&self) -> &ValidatedConfig {
        &self.config
    }

    /// Greatest packet endpoint observed so far.
    pub const fn latest_endpoint(&self) -> Option<u64> {
        self.latest_endpoint
    }

    /// First source coordinate in the current recoding window.
    pub const fn window_start(&self) -> u64 {
        self.basis.first_source()
    }

    /// Number of innovative equations currently available for recoding.
    pub fn rank(&self) -> usize {
        self.basis.rank()
    }

    /// Process an uncoded source packet.
    pub fn push_systematic(
        &mut self,
        packet: &SystematicPacket,
    ) -> Result<RecoderUpdate, RecodeError> {
        self.push_parts(
            packet.context(),
            packet.source_sequence(),
            &[Gf256::ONE],
            packet.payload(),
        )
    }

    /// Process a source-generated repair by regenerating its implicit vector.
    pub fn push_repair(
        &mut self,
        packet: &SourceRepairPacket,
    ) -> Result<RecoderUpdate, RecodeError> {
        let coefficients = packet.coefficients(&self.config, &self.cauchy)?;
        self.push_parts(
            packet.context(),
            packet.first_source(),
            &coefficients,
            packet.payload(),
        )
    }

    /// Process either source-generated packet kind.
    pub fn push_source_packet(
        &mut self,
        packet: &SourcePacket,
    ) -> Result<RecoderUpdate, RecodeError> {
        match packet {
            SourcePacket::Systematic(packet) => self.push_systematic(packet),
            SourcePacket::Repair(packet) => self.push_repair(packet),
        }
    }

    /// Process an already recoded packet.
    pub fn push_recoded(&mut self, packet: &RecodedPacket) -> Result<RecoderUpdate, RecodeError> {
        self.push_equation(packet.equation())
    }

    /// Process an explicit finite-support coding equation.
    pub fn push_equation(
        &mut self,
        equation: &PacketEquation,
    ) -> Result<RecoderUpdate, RecodeError> {
        self.push_parts(
            equation.context(),
            equation.first_source(),
            equation.coefficients(),
            equation.payload(),
        )
    }

    fn push_parts(
        &mut self,
        context: crate::CodingContext,
        first_source: u64,
        coefficients: &[Gf256],
        payload: &[u8],
    ) -> Result<RecoderUpdate, RecodeError> {
        if context != self.config.context() {
            return Err(crate::PacketError::ContextMismatch {
                expected: self.config.context(),
                actual: context,
            }
            .into());
        }
        let endpoint = first_source + (coefficients.len() as u64 - 1);
        let advances = self.latest_endpoint.is_none_or(|latest| endpoint > latest);
        let window_offset = self.config.recoding_window() as u64 - 1;
        let prospective_window_start = if advances {
            endpoint.saturating_sub(window_offset)
        } else {
            self.basis.first_source()
        };
        self.validate_parts(
            first_source,
            coefficients,
            payload,
            prospective_window_start,
        )?;

        let mut evicted = 0;
        if advances {
            if prospective_window_start > self.basis.first_source() {
                evicted = self.basis.advance_to(prospective_window_start)?;
            }
            self.latest_endpoint = Some(endpoint);
        }
        let insertion = match self.basis.insert_parts(first_source, coefficients, payload) {
            Ok(BasisInsert::Innovative { pivot_source, .. }) => {
                RecoderInsert::Innovative { pivot_source }
            }
            Ok(BasisInsert::Dependent) => RecoderInsert::Dependent,
            Err(BasisError::InconsistentEquation) => RecoderInsert::Inconsistent,
            Err(error) => return Err(error.into()),
        };
        Ok(RecoderUpdate {
            insertion,
            evicted,
            rank: self.basis.rank(),
        })
    }

    /// Combine retained innovative rows with caller-supplied GF(256) weights.
    pub fn recode(&self, weights: &[Gf256]) -> Result<RecodedPacket, RecodeError> {
        if weights.len() != self.basis.rank() {
            return Err(RecodeError::WrongCoefficientCount {
                expected: self.basis.rank(),
                actual: weights.len(),
            });
        }
        let Some((first_source, coefficients, payload)) = self.basis.combine_rows(weights) else {
            return Err(RecodeError::ZeroCombination);
        };
        Ok(RecodedPacket::new(
            &self.config,
            first_source,
            coefficients,
            payload,
        )?)
    }

    fn validate_parts(
        &self,
        first_source: u64,
        coefficients: &[Gf256],
        payload: &[u8],
        window_start: u64,
    ) -> Result<(), BasisError> {
        if payload.len() != self.config.symbol_len() {
            return Err(BasisError::WrongPayloadLength {
                expected: self.config.symbol_len(),
                actual: payload.len(),
            });
        }
        let window_last = window_start
            .checked_add(self.config.recoding_window() as u64 - 1)
            .ok_or(BasisError::WindowSequenceOverflow)?;
        for (offset, &coefficient) in coefficients.iter().enumerate() {
            if coefficient == Gf256::ZERO {
                continue;
            }
            let source_sequence = first_source + offset as u64;
            if source_sequence < window_start || source_sequence > window_last {
                return Err(BasisError::NonzeroOutsideWindow { source_sequence });
            }
        }
        Ok(())
    }
}
