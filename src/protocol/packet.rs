//! Global coding-vector equations shared by decoders and recoders.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use crate::{CauchyAllocator, CodingContext, Gf256, PacketError, ValidatedConfig};

/// An uncoded source packet with an implicit unit coding vector.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystematicPacket {
    context: CodingContext,
    source_sequence: u64,
    payload: Arc<[u8]>,
}

impl SystematicPacket {
    /// Construct a systematic packet for one source symbol.
    pub fn new(
        config: &ValidatedConfig,
        source_sequence: u64,
        payload: Vec<u8>,
    ) -> Result<Self, PacketError> {
        Self::from_shared(config, source_sequence, Arc::from(payload))
    }

    /// Construct a systematic packet from a shared payload buffer.
    pub(crate) fn from_shared(
        config: &ValidatedConfig,
        source_sequence: u64,
        payload: Arc<[u8]>,
    ) -> Result<Self, PacketError> {
        validate_payload(config, &payload)?;
        Ok(Self {
            context: config.context(),
            source_sequence,
            payload,
        })
    }

    /// Coding context that produced this packet.
    pub const fn context(&self) -> CodingContext {
        self.context
    }

    /// Absolute sequence number of the source symbol.
    pub const fn source_sequence(&self) -> u64 {
        self.source_sequence
    }

    /// Uncoded source payload.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Expand the implicit unit vector into a packet equation.
    pub fn equation(&self, config: &ValidatedConfig) -> Result<PacketEquation, PacketError> {
        ensure_context(config, self.context)?;
        PacketEquation::systematic(config, self.source_sequence, self.payload.to_vec())
    }
}

/// A source-generated repair with a deterministic implicit Cauchy vector.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceRepairPacket {
    context: CodingContext,
    endpoint: u64,
    payload: Vec<u8>,
}

impl SourceRepairPacket {
    /// Construct a source repair at a valid configured schedule endpoint.
    pub fn new(
        config: &ValidatedConfig,
        endpoint: u64,
        payload: Vec<u8>,
    ) -> Result<Self, PacketError> {
        validate_payload(config, &payload)?;
        repair_serial(config.context(), endpoint)?;
        Ok(Self {
            context: config.context(),
            endpoint,
            payload,
        })
    }

    /// Coding context that produced this repair.
    pub const fn context(&self) -> CodingContext {
        self.context
    }

    /// Greatest source sequence included by this repair.
    pub const fn endpoint(&self) -> u64 {
        self.endpoint
    }

    /// Zero-based serial number derived from the configured repair schedule.
    pub fn repair_serial(&self) -> Result<u64, PacketError> {
        repair_serial(self.context, self.endpoint)
    }

    /// Number of represented sources, shortened only at stream startup.
    pub fn span(&self) -> usize {
        repair_span(self.context, self.endpoint)
    }

    /// First source sequence included by this repair.
    pub fn first_source(&self) -> u64 {
        self.endpoint + 1 - self.span() as u64
    }

    /// Encoded repair payload.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Regenerate the deterministic coding vector omitted from the packet.
    pub fn coefficients(
        &self,
        config: &ValidatedConfig,
        cauchy: &CauchyAllocator,
    ) -> Result<Vec<Gf256>, PacketError> {
        ensure_context(config, self.context)?;
        ensure_context_value(self.context, cauchy.context())?;
        let mut out = vec![Gf256::ZERO; self.span()];
        let (_, written) =
            fill_repair_coefficients(config.context(), cauchy, self.endpoint, &mut out)?;
        debug_assert_eq!(written, out.len());
        Ok(out)
    }

    /// Expand the implicit Cauchy vector into a packet equation.
    pub fn equation(
        &self,
        config: &ValidatedConfig,
        cauchy: &CauchyAllocator,
    ) -> Result<PacketEquation, PacketError> {
        PacketEquation::new(
            config,
            self.first_source(),
            self.coefficients(config, cauchy)?,
            self.payload.clone(),
        )
    }
}

/// A packet emitted directly by a source encoder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SourcePacket {
    /// An uncoded source symbol.
    Systematic(SystematicPacket),
    /// A source-generated repair with implicit Cauchy coefficients.
    Repair(SourceRepairPacket),
}

impl SourcePacket {
    /// Expand either source packet kind into its global coding equation.
    pub fn equation(
        &self,
        config: &ValidatedConfig,
        cauchy: &CauchyAllocator,
    ) -> Result<PacketEquation, PacketError> {
        match self {
            Self::Systematic(packet) => packet.equation(config),
            Self::Repair(packet) => packet.equation(config, cauchy),
        }
    }
}

/// An intermediate-node packet carrying an explicit global coding vector.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecodedPacket {
    equation: PacketEquation,
}

impl RecodedPacket {
    /// Construct and validate an explicit recoded equation.
    pub fn new(
        config: &ValidatedConfig,
        first_source: u64,
        coefficients: Vec<Gf256>,
        payload: Vec<u8>,
    ) -> Result<Self, PacketError> {
        Ok(Self {
            equation: PacketEquation::new(config, first_source, coefficients, payload)?,
        })
    }

    /// Borrow the explicit coding equation.
    pub const fn equation(&self) -> &PacketEquation {
        &self.equation
    }

    /// Consume the packet and return its explicit coding equation.
    pub fn into_equation(self) -> PacketEquation {
        self.equation
    }
}

/// One finite-support coding equation and its corresponding payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PacketEquation {
    context: CodingContext,
    first_source: u64,
    coefficients: Vec<Gf256>,
    payload: Vec<u8>,
}

fn validate_payload(config: &ValidatedConfig, payload: &[u8]) -> Result<(), PacketError> {
    if payload.len() != config.symbol_len() {
        return Err(PacketError::WrongPayloadLength {
            expected: config.symbol_len(),
            actual: payload.len(),
        });
    }
    Ok(())
}

pub(crate) fn repair_span(context: CodingContext, endpoint: u64) -> usize {
    let available = endpoint.saturating_add(1);
    usize::try_from(available)
        .unwrap_or(usize::MAX)
        .min(context.encoding_window())
}

pub(crate) fn repair_serial(context: CodingContext, endpoint: u64) -> Result<u64, PacketError> {
    let packet_count = endpoint
        .checked_add(1)
        .ok_or(PacketError::SequenceOverflow)?;
    let interval = context.source_packets_per_repair() as u64;
    if packet_count % interval != 0 {
        return Err(PacketError::InvalidRepairEndpoint {
            endpoint,
            source_packets_per_repair: context.source_packets_per_repair(),
        });
    }
    Ok(packet_count / interval - 1)
}

/// Populate `out` with the deterministic Cauchy coefficients for `endpoint`,
/// returning `(first_source, span)` without heap allocation.
pub(crate) fn fill_repair_coefficients(
    context: CodingContext,
    cauchy: &CauchyAllocator,
    endpoint: u64,
    out: &mut [Gf256],
) -> Result<(u64, usize), PacketError> {
    ensure_context_value(context, cauchy.context())?;
    let serial = repair_serial(context, endpoint)?;
    let span = repair_span(context, endpoint);
    debug_assert!(out.len() >= span);
    let first_source = endpoint + 1 - span as u64;
    let repair_identifier = cauchy.repair_identifier(serial);
    for (offset, dst) in out[..span].iter_mut().enumerate() {
        *dst = cauchy
            .coefficient_with_repair_identifier(first_source + offset as u64, repair_identifier);
    }
    Ok((first_source, span))
}

/// Validate a borrowed coding vector and payload identically to [`PacketEquation::new`].
pub(crate) fn validate_raw_equation(
    config: &ValidatedConfig,
    first_source: u64,
    coefficients: &[Gf256],
    payload: &[u8],
) -> Result<(), PacketError> {
    if coefficients.is_empty() {
        return Err(PacketError::EmptyCoefficients);
    }
    if coefficients.len() > config.recoding_window() {
        return Err(PacketError::SupportTooWide {
            span: coefficients.len(),
            maximum: config.recoding_window(),
        });
    }
    if coefficients.iter().all(|value| value.is_zero()) {
        return Err(PacketError::ZeroCodingVector);
    }
    if coefficients.first() == Some(&Gf256::ZERO) || coefficients.last() == Some(&Gf256::ZERO) {
        return Err(PacketError::ZeroBoundaryCoefficient);
    }
    if payload.len() != config.symbol_len() {
        return Err(PacketError::WrongPayloadLength {
            expected: config.symbol_len(),
            actual: payload.len(),
        });
    }
    let span_minus_one =
        u64::try_from(coefficients.len() - 1).map_err(|_| PacketError::SequenceOverflow)?;
    first_source
        .checked_add(span_minus_one)
        .ok_or(PacketError::SequenceOverflow)?;
    Ok(())
}

impl PacketEquation {
    /// Validate and construct a finite-support packet equation.
    pub fn new(
        config: &ValidatedConfig,
        first_source: u64,
        coefficients: Vec<Gf256>,
        payload: Vec<u8>,
    ) -> Result<Self, PacketError> {
        validate_raw_equation(config, first_source, &coefficients, &payload)?;
        Ok(Self {
            context: config.context(),
            first_source,
            coefficients,
            payload,
        })
    }

    /// Coding context that produced this equation.
    pub const fn context(&self) -> CodingContext {
        self.context
    }

    /// Construct a systematic source equation with coding vector `[1]`.
    pub fn systematic(
        config: &ValidatedConfig,
        source_sequence: u64,
        payload: Vec<u8>,
    ) -> Result<Self, PacketError> {
        Self::new(config, source_sequence, vec![Gf256::ONE], payload)
    }

    /// First absolute source coordinate represented by the coding vector.
    pub const fn first_source(&self) -> u64 {
        self.first_source
    }

    /// Last absolute source coordinate represented by the coding vector.
    pub fn last_source(&self) -> u64 {
        self.first_source + (self.coefficients.len() as u64 - 1)
    }

    /// Finite coding-vector span, including represented zero coefficients.
    pub fn coefficients(&self) -> &[Gf256] {
        &self.coefficients
    }

    /// Packet payload interpreted as GF(256) polynomial-basis bytes.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Consume the equation and return its coding vector and payload.
    pub fn into_parts(self) -> (u64, Vec<Gf256>, Vec<u8>) {
        (self.first_source, self.coefficients, self.payload)
    }
}

fn ensure_context(config: &ValidatedConfig, actual: CodingContext) -> Result<(), PacketError> {
    ensure_context_value(config.context(), actual)
}

fn ensure_context_value(expected: CodingContext, actual: CodingContext) -> Result<(), PacketError> {
    if expected != actual {
        return Err(PacketError::ContextMismatch { expected, actual });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    fn config() -> ValidatedConfig {
        let config = Config {
            symbol_len: 4,
            ..Config::default()
        };
        config.validate().unwrap()
    }

    #[test]
    fn systematic_equation_has_unit_vector() {
        let equation = PacketEquation::systematic(&config(), 42, vec![1, 2, 3, 4]).unwrap();
        assert_eq!(equation.first_source(), 42);
        assert_eq!(equation.last_source(), 42);
        assert_eq!(equation.coefficients(), &[Gf256::ONE]);
    }

    #[test]
    fn rejects_zero_and_overwide_vectors() {
        assert_eq!(
            PacketEquation::new(&config(), 0, vec![Gf256::ZERO], vec![0; 4]),
            Err(PacketError::ZeroCodingVector)
        );
        assert!(matches!(
            PacketEquation::new(&config(), 0, vec![Gf256::ONE; 65], vec![0; 4]),
            Err(PacketError::SupportTooWide { .. })
        ));
        assert_eq!(
            PacketEquation::new(&config(), 0, vec![Gf256::ONE, Gf256::ZERO], vec![0; 4]),
            Err(PacketError::ZeroBoundaryCoefficient)
        );
    }

    #[test]
    fn rejects_source_sequence_overflow() {
        assert_eq!(
            PacketEquation::new(
                &config(),
                u64::MAX,
                vec![Gf256::ONE, Gf256::ONE],
                vec![0; 4]
            ),
            Err(PacketError::SequenceOverflow)
        );
    }

    #[test]
    fn repair_endpoint_must_match_schedule() {
        assert_eq!(
            SourceRepairPacket::new(&config(), 2, vec![0; 4]),
            Err(PacketError::InvalidRepairEndpoint {
                endpoint: 2,
                source_packets_per_repair: 2,
            })
        );
    }

    #[test]
    fn equation_validates_payload_and_round_trips_parts() {
        let config = config();
        assert_eq!(
            SystematicPacket::new(&config, 0, vec![0; 3]),
            Err(PacketError::WrongPayloadLength {
                expected: 4,
                actual: 3,
            })
        );
        assert_eq!(
            PacketEquation::new(&config, 0, vec![], vec![0; 4]),
            Err(PacketError::EmptyCoefficients)
        );
        assert_eq!(
            PacketEquation::new(&config, 0, vec![Gf256::ONE], vec![0; 3]),
            Err(PacketError::WrongPayloadLength {
                expected: 4,
                actual: 3,
            })
        );

        let coefficients = vec![Gf256::ONE, Gf256::ZERO, Gf256::from_raw(2)];
        let equation = PacketEquation::new(&config, 4, coefficients.clone(), vec![1; 4]).unwrap();
        assert_eq!(equation.context(), config.context());
        assert_eq!(equation.last_source(), 6);
        assert_eq!(equation.into_parts(), (4, coefficients, vec![1; 4]));

        let systematic =
            SourcePacket::Systematic(SystematicPacket::new(&config, 0, vec![1; 4]).unwrap());
        assert_eq!(
            systematic
                .equation(&config, &CauchyAllocator::new(&config))
                .unwrap()
                .first_source(),
            0
        );
        let repair = SourcePacket::Repair(SourceRepairPacket::new(&config, 1, vec![2; 4]).unwrap());
        assert_eq!(
            repair
                .equation(&config, &CauchyAllocator::new(&config))
                .unwrap()
                .last_source(),
            1
        );
    }
}
