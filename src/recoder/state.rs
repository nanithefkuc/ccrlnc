//! Bounded-window intermediate-node recoding.

use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use gfm::incremental::EchelonMode;

use crate::basis::SlidingEchelon;
use crate::protocol::{MAX_DECODING_WINDOW, fill_repair_coefficients, validate_raw_equation};
use crate::{
    BasisError, CauchyAllocator, CodingContext, Gf256, Innovation, PacketEquation, PacketError,
    RecodeError, RecodedPacket, SourcePacket, SourceRepairPacket, SystematicPacket,
    ValidatedConfig,
};

/// Result of processing one packet at an intermediate node.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoderUpdate {
    /// Innovation status of the incoming packet.
    pub innovation: Innovation,
    /// Number of equations discarded while advancing the recoding window.
    pub evicted: usize,
    /// Basis rank after eviction and insertion.
    pub rank: usize,
}

/// An intermediate-node innovative basis constrained to `recoding_window`
/// source coordinates.
pub struct Recoder {
    config: ValidatedConfig,
    cauchy: CauchyAllocator,
    basis: SlidingEchelon,
    latest_endpoint: Option<u64>,
}

impl fmt::Debug for Recoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recoder")
            .field("window_start", &self.basis.first_source())
            .field("rank", &self.basis.rank())
            .field("latest_endpoint", &self.latest_endpoint)
            .finish_non_exhaustive()
    }
}

impl Recoder {
    /// Construct an empty recoder whose source stream begins at sequence zero.
    pub fn new(config: ValidatedConfig) -> Self {
        let cauchy = CauchyAllocator::new(&config);
        let basis = SlidingEchelon::new(
            0,
            config.recoding_window(),
            config.symbol_len(),
            EchelonMode::Forward,
        )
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

    /// Last source coordinate in the current recoding window.
    pub fn window_end(&self) -> u64 {
        self.basis.first_source() + (self.config.recoding_window() as u64 - 1)
    }

    /// Number of innovative equations currently available for recoding.
    pub const fn rank(&self) -> usize {
        self.basis.rank()
    }

    /// Whether the recoder currently retains no equations.
    pub const fn is_empty(&self) -> bool {
        self.basis.rank() == 0
    }

    /// Absolute pivot coordinates of the retained equations, ascending.
    ///
    /// [`Recoder::recode`] and [`Recoder::recode_into`] consume one mixing
    /// weight per retained equation in exactly this order.
    pub fn pivots(&self) -> impl Iterator<Item = u64> + '_ {
        self.basis.pivots()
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

    /// Process a raw uncoded source payload without packet wrapping or heap
    /// allocation.
    pub fn push_systematic_raw(
        &mut self,
        source_sequence: u64,
        payload: &[u8],
    ) -> Result<RecoderUpdate, RecodeError> {
        self.push_parts(
            self.config.context(),
            source_sequence,
            &[Gf256::ONE],
            payload,
        )
    }

    /// Process a source-generated repair by regenerating its implicit vector.
    pub fn push_repair(
        &mut self,
        packet: &SourceRepairPacket,
    ) -> Result<RecoderUpdate, RecodeError> {
        if packet.context() != self.config.context() {
            return Err(PacketError::ContextMismatch {
                expected: self.config.context(),
                actual: packet.context(),
            }
            .into());
        }
        self.push_repair_raw(packet.endpoint(), packet.payload())
    }

    /// Process a raw source-generated repair payload without packet wrapping or
    /// heap allocation.
    pub fn push_repair_raw(
        &mut self,
        endpoint: u64,
        payload: &[u8],
    ) -> Result<RecoderUpdate, RecodeError> {
        let mut coefficients = [Gf256::ZERO; MAX_DECODING_WINDOW];
        let (first_source, span) = fill_repair_coefficients(
            self.config.context(),
            &self.cauchy,
            endpoint,
            &mut coefficients,
        )?;
        self.push_parts(
            self.config.context(),
            first_source,
            &coefficients[..span],
            payload,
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

    /// Process a raw explicit finite-support coding equation without packet
    /// wrapping or heap allocation.
    pub fn push_equation_raw(
        &mut self,
        first_source: u64,
        coefficients: &[Gf256],
        payload: &[u8],
    ) -> Result<RecoderUpdate, RecodeError> {
        validate_raw_equation(&self.config, first_source, coefficients, payload)?;
        self.push_parts(self.config.context(), first_source, coefficients, payload)
    }

    /// Combine retained innovative rows with caller-supplied GF(256) weights
    /// into reusable caller buffers without steady-state heap allocation.
    ///
    /// Returns the starting absolute source coordinate of the emitted equation.
    /// Weights are matched to retained equations in ascending pivot order; see
    /// [`Recoder::pivots`].
    pub fn recode_into(
        &self,
        weights: &[Gf256],
        coeffs_out: &mut Vec<Gf256>,
        payload_out: &mut [u8],
    ) -> Result<u64, RecodeError> {
        if weights.len() != self.basis.rank() {
            return Err(RecodeError::WrongCoefficientCount {
                expected: self.basis.rank(),
                actual: weights.len(),
            });
        }
        if payload_out.len() != self.config.symbol_len() {
            return Err(BasisError::WrongPayloadLength {
                expected: self.config.symbol_len(),
                actual: payload_out.len(),
            }
            .into());
        }
        let Some(first_source) = self
            .basis
            .combine_rows_into(weights, coeffs_out, payload_out)
        else {
            return Err(RecodeError::ZeroCombination);
        };
        Ok(first_source)
    }

    /// Combine retained innovative rows with caller-supplied GF(256) weights.
    ///
    /// Weights are matched to retained equations in ascending pivot order; see
    /// [`Recoder::pivots`].
    pub fn recode(&self, weights: &[Gf256]) -> Result<RecodedPacket, RecodeError> {
        let mut coefficients = Vec::with_capacity(self.config.recoding_window());
        let mut payload = vec![0u8; self.config.symbol_len()];
        let first_source = self.recode_into(weights, &mut coefficients, &mut payload)?;
        Ok(RecodedPacket::new(
            &self.config,
            first_source,
            coefficients,
            payload,
        )?)
    }

    fn push_parts(
        &mut self,
        context: CodingContext,
        first_source: u64,
        coefficients: &[Gf256],
        payload: &[u8],
    ) -> Result<RecoderUpdate, RecodeError> {
        if context != self.config.context() {
            return Err(PacketError::ContextMismatch {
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
        Ok(RecoderUpdate {
            innovation: self
                .basis
                .insert_prevalidated(first_source, coefficients, payload),
            evicted,
            rank: self.basis.rank(),
        })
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
            if coefficient.is_zero() {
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
