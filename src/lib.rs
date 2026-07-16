//! Cauchy-Caterpillar random linear network coding.
//!
//! CCRLNC is a systematic finite sliding-window code over GF(256). Source
//! repairs use deterministic Cauchy coefficients, while the global coding
//! vector representation also supports arbitrary intermediate-node recoding.
//!
//! # Example
//!
//! Encode a source symbol and deliver its systematic packet to an incremental
//! decoder:
//!
//! ```
//! use ccrlnc::{Config, DecoderEvent, IncrementalDecoder, SourceEncoder};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let config = Config::default().validate()?;
//! let payload = vec![0x42; config.symbol_len()];
//!
//! let mut encoder = SourceEncoder::new(config.clone());
//! let packet = encoder.push_source(&payload)?;
//!
//! let mut decoder = IncrementalDecoder::new(config);
//! let update = decoder.push_systematic(&packet)?;
//! assert_eq!(
//!     update.events,
//!     vec![DecoderEvent::Decoded {
//!         source_sequence: 0,
//!         payload,
//!     }],
//! );
//! # Ok(())
//! # }
//! ```

pub mod algebra;
pub mod basis;
pub mod decoder;
pub mod encoder;
pub mod error;
mod kernel;
pub mod protocol;
pub mod recoder;

pub use algebra::{CauchyAllocator, Gf256};
pub use basis::{BasisInsert, RrefBasis};
pub use decoder::DenseDecoder;
pub use decoder::{
    DecoderEvent, DecoderInnovation, DecoderStatus, DecoderUpdate, IncrementalDecoder,
};
pub use encoder::SourceEncoder;
pub use error::{
    BasisError, ConfigError, DecodeError, DecoderError, EncodeError, PacketError, RecodeError,
    SequenceError,
};
pub use protocol::{
    CodingContext, Config, PacketEquation, RecodedPacket, SequenceUnwrapper, SourcePacket,
    SourceRepairPacket, SystematicPacket, ValidatedConfig,
};
pub use recoder::{Recoder, RecoderInsert, RecoderUpdate};
