// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Compact `no_std` binary `Encode` and `Decode`.
//!
//! [`Encode`] turns a value into a canonical byte stream and [`Decode`] turns
//! that stream back into a value. The codec is generic: any type that
//! implements the two traits round-trips, including the `vtty_core` model
//! types, the reference `State` sink, and `vtty_status::ProgramStatus`.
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
//! - Integers: fixed-width little-endian.
//! - Floats: IEEE-754 bit patterns, little-endian (`f32`/`u32`, `f64`/`u64`).
//! - `bool`: one byte, `0` or `1`.
//! - `char`: its `u32` code point, little-endian.
//! - `()`: zero bytes.
//! - Slices, strings and collections: an LEB128 item/byte count followed by
//!   the items.
//! - Enums: one discriminant byte followed by the variant payload.
//!
//! ## Guarantees
//!
//! Encoding never allocates or panics. Decoding allocates only in proportion to
//! the bytes actually read, so a bogus length prefix cannot force a large
//! allocation: it fails with [`DecodeError::UnexpectedEof`] instead.

#![no_std]
#![deny(missing_docs)]
#![forbid(unsafe_code)]
#![expect(
    clippy::cast_possible_truncation,
    reason = "fixed-width encoding truncates to target-width types where the range is known-safe"
)]

extern crate alloc;

mod decoder;
mod error;
mod impls;
mod io;
mod traits;
mod varint;
mod vtty;

pub use decoder::{DecodeIter, Decoder, decode_from_slice, decode_iter, encode_to_vec};
pub use error::{DecodeError, EncodeError};
pub use io::{Read, SliceReader, SliceWriter, VecWriter, Write};
pub use traits::{Decode, Encode};

#[cfg(test)]
mod tests;
