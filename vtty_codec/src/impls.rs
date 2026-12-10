// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Built-in implementations for primitives and standard containers.

use alloc::string::String;
use alloc::vec::Vec;

use compact_str::CompactString;
use smallvec::SmallVec;

use crate::error::{DecodeError, EncodeError};
use crate::io::{Read, Write};
use crate::traits::{Decode, Encode};
use crate::varint::{decode_varint, encode_varint};

macro_rules! impl_fixed_int {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl Encode for $ty {
                fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
                    writer.write(&self.to_le_bytes())
                }
            }

            impl Decode for $ty {
                fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
                    let mut buf = [0_u8; core::mem::size_of::<$ty>()];
                    reader.read_exact(&mut buf)?;
                    Ok(<$ty>::from_le_bytes(buf))
                }
            }
        )+
    };
}

impl_fixed_int!(u8, u16, u32, u64, i32);

impl Encode for bool {
    fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
        writer.write_byte(u8::from(*self))
    }
}

impl Decode for bool {
    fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
        match reader.read_byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(DecodeError::InvalidValue),
        }
    }
}

impl Encode for char {
    fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
        u32::from(*self).encode(writer)
    }
}

impl Decode for char {
    fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
        Self::from_u32(u32::decode(reader)?).ok_or(DecodeError::InvalidValue)
    }
}

impl Encode for f32 {
    fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
        self.to_bits().encode(writer)
    }
}

impl Decode for f32 {
    fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
        Ok(Self::from_bits(u32::decode(reader)?))
    }
}

impl Encode for f64 {
    fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
        self.to_bits().encode(writer)
    }
}

impl Decode for f64 {
    fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
        Ok(Self::from_bits(u64::decode(reader)?))
    }
}

impl Encode for () {
    fn encode<W: Write + ?Sized>(&self, _writer: &mut W) -> Result<(), EncodeError> {
        Ok(())
    }
}

impl Decode for () {
    fn decode<R: Read + ?Sized>(_reader: &mut R) -> Result<Self, DecodeError> {
        Ok(())
    }
}

impl<T: Encode> Encode for Option<T> {
    fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
        match self {
            Self::None => false.encode(writer),
            Self::Some(value) => {
                true.encode(writer)?;
                value.encode(writer)
            }
        }
    }
}

impl<T: Decode> Decode for Option<T> {
    fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
        if bool::decode(reader)? {
            T::decode(reader).map(Self::Some)
        } else {
            Ok(Self::None)
        }
    }
}

impl<T: Encode> Encode for [T] {
    fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
        encode_varint(writer, self.len())?;
        for item in self {
            item.encode(writer)?;
        }
        Ok(())
    }
}

impl<T: Encode> Encode for Vec<T> {
    fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
        self.as_slice().encode(writer)
    }
}

impl<T: Decode> Decode for Vec<T> {
    fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
        decode_seq(reader)
    }
}

impl<T: Encode, const N: usize> Encode for SmallVec<T, N> {
    fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
        self.as_ref().encode(writer)
    }
}

impl<T: Decode, const N: usize> Decode for SmallVec<T, N> {
    fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
        decode_seq(reader)
    }
}

/// Decode a length-prefixed sequence of `T`s into any `FromIterator`
/// collection.
fn decode_seq<R: Read + ?Sized, T: Decode, C: FromIterator<T>>(
    reader: &mut R,
) -> Result<C, DecodeError> {
    let len = decode_varint(reader)?;
    // A non-ZST element costs at least one byte, so a prefix past the end can
    // never be satisfied: reject before `collect` allocates. ZSTs skip it.
    if size_of::<T>() > 0 && reader.len_hint().is_some_and(|remaining| len > remaining) {
        return Err(DecodeError::UnexpectedEof);
    }
    // The element count is untrusted, so report no lower bound: `collect` then
    // grows with the decoded elements instead of reserving the whole prefix.
    UnknownSize((0..len).map(|_| T::decode(reader))).collect()
}

/// Iterator adapter that hides its inner length, so a collection allocates as
/// it decodes rather than up front from an untrusted prefix.
struct UnknownSize<I>(I);

impl<I: Iterator> Iterator for UnknownSize<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, self.0.size_hint().1)
    }
}

impl Encode for str {
    fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
        self.as_bytes().encode(writer)
    }
}

impl Encode for String {
    fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
        self.as_str().encode(writer)
    }
}

impl Decode for String {
    fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
        Self::from_utf8(Vec::<u8>::decode(reader)?).map_err(|_| DecodeError::InvalidValue)
    }
}

impl Encode for CompactString {
    fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
        self.as_str().encode(writer)
    }
}

impl Decode for CompactString {
    fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
        Self::from_utf8(Vec::<u8>::decode(reader)?).map_err(|_| DecodeError::InvalidValue)
    }
}

/// Encodes a `bitflags` value as its underlying integer bits, losslessly
/// (`from_bits_retain` keeps bits the current build does not know about).
#[macro_export]
macro_rules! impl_bitflags_codec {
    ($($ty:ty => $bits:ty),+ $(,)?) => {
        $(
            impl Encode for $ty {
                fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
                    self.bits().encode(writer)
                }
            }

            impl Decode for $ty {
                fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
                    Ok(Self::from_bits_retain(<$bits>::decode(reader)?))
                }
            }
        )+
    };
}

/// Encode a fieldless enum as one discriminant byte; unknown tags fail to decode.
#[macro_export]
macro_rules! impl_tagged_codec {
    ($ty:ty, $($tag:literal => $variant:path),+ $(,)?) => {
        impl Encode for $ty {
            fn encode<W: Write + ?Sized>(&self, writer: &mut W) -> Result<(), EncodeError> {
                match *self {
                    $($variant => writer.write_byte($tag),)+
                    _ => Err(EncodeError::UnknownVariant),
                }
            }
        }

        impl Decode for $ty {
            fn decode<R: Read + ?Sized>(reader: &mut R) -> Result<Self, DecodeError> {
                match u8::decode(reader)? {
                    $($tag => Ok($variant),)+
                    _ => Err(DecodeError::InvalidValue),
                }
            }
        }
    };
}
