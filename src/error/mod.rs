//! Errors produced by CCRLNC operations.

mod types;

pub use types::{
    BasisError, ConfigError, DecodeError, DecoderError, EncodeError, PacketError, RecodeError,
    SequenceError,
};
