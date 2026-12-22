//! Coding-context, packet, and sequence protocol types.

mod config;
mod packet;
mod sequence;

pub use config::{CodingContext, Config, FIELD_SIZE, MAX_DECODING_WINDOW, ValidatedConfig};
pub use packet::{
    PacketEquation, RecodedPacket, SourcePacket, SourceRepairPacket, SystematicPacket,
};
pub(crate) use packet::{fill_repair_coefficients, validate_raw_equation};
pub use sequence::SequenceUnwrapper;
