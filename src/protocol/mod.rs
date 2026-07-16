//! Coding-context, packet, and sequence protocol types.

pub mod config;
pub mod packet;
pub mod sequence;

pub use config::{CodingContext, Config, ValidatedConfig};
pub use packet::{
    PacketEquation, RecodedPacket, SourcePacket, SourceRepairPacket, SystematicPacket,
};
pub use sequence::SequenceUnwrapper;
