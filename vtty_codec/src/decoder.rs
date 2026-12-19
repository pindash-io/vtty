// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Top-level helpers and streaming/iterator decoders.

use alloc::vec::Vec;
use core::fmt;
use core::marker::PhantomData;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{DecodeError, EncodeError, map_decode_error, map_encode_error};

/// A streaming, push-based decoder.
///
/// Feed bytes incrementally and receive the value once its complete encoding
/// has arrived.
///
/// Unlike [`decode_from_slice`], which needs the whole buffer up front, this
/// retains partial input across calls. Each feed re-decodes the buffered
/// prefix, so prefer a few large chunks over many one-byte feeds.
pub struct Decoder<T> {
    buf: Vec<u8>,
    marker: PhantomData<fn() -> T>,
}

impl<T> fmt::Debug for Decoder<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Decoder").field("buf", &self.buf).finish_non_exhaustive()
    }
}

impl<T> Decoder<T> {
    /// An empty decoder.
    #[inline]
    pub const fn new() -> Self {
        Self { buf: Vec::new(), marker: PhantomData }
    }
}

impl<T> Default for Decoder<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: DeserializeOwned> Decoder<T> {
    /// Feeds `chunk`, returning the value once complete.
    ///
    /// `Ok(None)` means more bytes are needed.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] when the buffered bytes are not a valid encoding
    /// of `T`; a short buffer is not an error.
    pub fn advance(&mut self, chunk: &[u8]) -> Result<Option<T>, DecodeError> {
        self.buf.extend_from_slice(chunk);
        match postcard::take_from_bytes::<T>(&self.buf) {
            Ok((value, remaining)) => {
                let consumed = self.buf.len() - remaining.len();
                self.buf.drain(..consumed);
                Ok(Some(value))
            }
            Err(postcard::Error::DeserializeUnexpectedEnd) => Ok(None),
            Err(error) => Err(map_decode_error(error)),
        }
    }

    /// Decodes the final buffered value.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError::UnexpectedEof`] when the buffer is truncated,
    /// [`DecodeError::TrailingBytes`] when a complete value is followed by
    /// bytes, and any other [`DecodeError`] a malformed encoding produces.
    pub fn finish(self) -> Result<T, DecodeError> {
        let (value, remaining) =
            postcard::take_from_bytes::<T>(&self.buf).map_err(map_decode_error)?;
        if remaining.is_empty() { Ok(value) } else { Err(DecodeError::TrailingBytes) }
    }
}

/// An iterator that decodes a sequence of values from a byte slice.
///
/// [`DecodeIter::next`] returns `None` at the end of the slice, `Some(Ok(T))`
/// for each complete value, and stops after the first `Some(Err(..))` (e.g. a
/// truncated trailing value).
#[must_use]
pub struct DecodeIter<'a, T> {
    remaining: &'a [u8],
    done: bool,
    marker: PhantomData<fn() -> T>,
}

impl<T> fmt::Debug for DecodeIter<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DecodeIter")
            .field("remaining", &self.remaining)
            .field("done", &self.done)
            .finish()
    }
}

impl<'a, T: DeserializeOwned> DecodeIter<'a, T> {
    /// Decodes values from `bytes`.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { remaining: bytes, done: false, marker: PhantomData }
    }
}

impl<T: DeserializeOwned> Iterator for DecodeIter<'_, T> {
    type Item = Result<T, DecodeError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done || self.remaining.is_empty() {
            return None;
        }
        match postcard::take_from_bytes::<T>(self.remaining) {
            Ok((value, rest)) => {
                // A zero-sized value consumes nothing; stop rather than loop.
                if rest.len() == self.remaining.len() {
                    self.done = true;
                }
                self.remaining = rest;
                Some(Ok(value))
            }
            Err(error) => {
                self.done = true;
                Some(Err(map_decode_error(error)))
            }
        }
    }
}

/// Encodes `value` into a freshly allocated `Vec<u8>`.
///
/// # Errors
///
/// Returns [`EncodeError`] when the encoding fails; the writer here grows, so
/// in practice only a value that rejects its own encoding does.
pub fn encode_to_vec<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, EncodeError> {
    postcard::to_allocvec(value).map_err(map_encode_error)
}

/// Decodes a value from `bytes`.
///
/// # Errors
///
/// Returns [`DecodeError`] when `bytes` is not a valid encoding of `T`.
pub fn decode_from_slice<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, DecodeError> {
    postcard::take_from_bytes(bytes).map(|(value, _)| value).map_err(map_decode_error)
}

/// Iterates over values decoded from `bytes`.
pub fn decode_iter<T: DeserializeOwned>(bytes: &[u8]) -> DecodeIter<'_, T> {
    DecodeIter::new(bytes)
}
