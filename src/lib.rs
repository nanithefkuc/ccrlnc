//! Cauchy-Caterpillar random linear network coding.
//!
//! CCRLNC is a systematic finite sliding-window code over GF(256). Source
//! repairs use deterministic Cauchy coefficients, while the global coding
//! vector representation also supports arbitrary intermediate-node recoding.
//!
//! Field arithmetic and SIMD byte-buffer kernels are provided internally by
//! `fgf` over the AES/Rijndael field (`0x11B`, generator `0x03`), and
//! incremental and dense elimination are provided internally by `gfm`. Neither
//! dependency is exposed in the public API.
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

#![cfg_attr(all(doctest, feature = "std"), doc = include_str!("../README.md"))]
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![warn(missing_debug_implementations)]

extern crate alloc;

mod algebra;
mod basis;
mod decoder;
mod encoder;
mod error;
mod protocol;
mod recoder;

pub use algebra::{CauchyAllocator, Gf256};
pub use basis::Innovation;
pub use decoder::{
    DecoderEvent, DecoderEventRef, DecoderStatus, DecoderUpdate, DenseDecoder, IncrementalDecoder,
};
pub use encoder::SourceEncoder;
pub use error::{
    BasisError, ConfigError, DecodeError, DecoderError, EncodeError, PacketError, RecodeError,
    SequenceError,
};
pub use protocol::{
    CodingContext, Config, FIELD_SIZE, MAX_DECODING_WINDOW, PacketEquation, RecodedPacket,
    SequenceUnwrapper, SourcePacket, SourceRepairPacket, SystematicPacket, ValidatedConfig,
};
pub use recoder::{Recoder, RecoderUpdate};
