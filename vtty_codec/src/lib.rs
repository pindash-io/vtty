// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Compact `no_std` binary codec, `serde`-backed via `postcard`.
//!
//! [`encode_to_vec`] turns a `serde` `Serialize` value into a canonical byte
//! stream and [`decode_from_slice`] turns it back. Any `serde` type
//! round-trips; `vtty_core` and `vtty_status` implement `Serialize`/
//! `Deserialize` behind their `serde` features (enabled here).
//!
//! ## Usage
//!
//! ```
//! use vtty_codec::{decode_from_slice, encode_to_vec};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let bytes = encode_to_vec(&vec![1u32, 2, 3])?;
//! assert_eq!(decode_from_slice::<Vec<u32>>(&bytes)?, vec![1, 2, 3]);
//! # Ok(())
//! # }
//! ```
//!
//! ## Wire format
//!
//! The [`postcard`] format:
//!
//! - Integers: LEB128 varint (signed values zigzag-encoded).
//! - Floats: IEEE-754 bit patterns, little-endian.
//! - `bool`: one byte, `0` or `1`.
//! - `char`: its `u32` code point, varint.
//! - `()`: zero bytes.
//! - Slices, strings and collections: a varint item/byte count followed by
//!   the items.
//! - Enums: a varint variant index followed by the payload.
//! - `Option`: one byte tag (`0`/`1`) followed by the value.
//!
//! ## Guarantees
//!
//! Encoding never allocates beyond the encoded size or panics. Decoding
//! allocates only in proportion to the bytes actually read, so a bogus length
//! prefix cannot force a large allocation: `postcard` fails on the truncated
//! input instead.

#![no_std]
#![deny(missing_docs)]
#![forbid(unsafe_code)]

extern crate alloc;

mod decoder;
mod error;

pub use decoder::{DecodeIter, Decoder, decode_from_slice, decode_iter, encode_to_vec};
pub use error::{DecodeError, EncodeError};
/// Re-exports the model crates whose `serde` impls this crate enables, so a
/// downstream user can encode `vtty_core`/`vtty_status` types through this
/// crate without adding the dependency themselves.
#[doc(hidden)]
pub use {vtty_core, vtty_status};

#[cfg(test)]
mod tests;
