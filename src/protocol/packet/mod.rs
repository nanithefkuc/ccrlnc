//! Packet representations and global coding equations.

mod equation;

pub use equation::{
    PacketEquation, RecodedPacket, SourcePacket, SourceRepairPacket, SystematicPacket,
};
