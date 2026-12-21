// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! On-wire formatting helpers.

use alloc::string::String;
use core::fmt::NumBuffer;

use compact_str::CompactString;

/// Zero-overhead compile-time dispatch for `char`, `&str`, `String`,
/// `CompactString`, and integers.
#[doc(hidden)]
pub trait AppendPart {
    /// Appends `self` to `out`, formatting integers into a stack buffer.
    fn append_to(self, out: &mut CompactString);
}

impl AppendPart for char {
    #[inline(always)]
    fn append_to(self, out: &mut CompactString) {
        out.push(self);
    }
}

impl AppendPart for &str {
    #[inline(always)]
    fn append_to(self, out: &mut CompactString) {
        out.push_str(self);
    }
}

impl AppendPart for String {
    #[inline(always)]
    fn append_to(self, out: &mut CompactString) {
        out.push_str(&self);
    }
}

impl AppendPart for CompactString {
    #[inline(always)]
    fn append_to(self, out: &mut CompactString) {
        out.push_str(&self);
    }
}

macro_rules! impl_append_int {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl AppendPart for $ty {
                #[inline(always)]
                fn append_to(self, out: &mut CompactString) {
                    let mut buf = NumBuffer::<Self>::new();
                    out.push_str(self.format_into(&mut buf));
                }
            }
        )+
    };
}

impl_append_int!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

/// Appends any mix of `char`, `&str`, and same-type integers into `out`.
#[macro_export]
macro_rules! push_seq {
    ($out:expr, $($part:expr),+ $(,)?) => {{
        $(
            $crate::AppendPart::append_to($part, ($out));
        )+
    }};
}

/// Formats a sequence of `char`, `&str`, and integers into a fresh
/// `CompactString`, starting from the given literal prefix.
#[macro_export]
macro_rules! format_seq {
    ($prefix:expr, $($part:expr),+ $(,)?) => {{
        let mut out = ::compact_str::CompactString::new($prefix);
        $crate::push_seq!(&mut out, $($part),+);
        out
    }};
}

/// Formats a single integer into a fresh `CompactString`.
#[macro_export]
macro_rules! format_num {
    ($n:expr $(,)?) => {{
        let mut buf = ::core::fmt::NumBuffer::new();
        ::compact_str::CompactString::new(($n).format_into(&mut buf))
    }};
}

#[cfg(test)]
mod tests {
    use compact_str::CompactString;

    #[test]
    fn format_seq_handles_char_str_and_int() {
        let row = 10_u32;
        let col = 20_u32;
        let s = format_seq!("\x1b[", row, ';', col, 'R');
        assert_eq!(s, "\x1b[10;20R");
    }

    #[test]
    fn format_num_formats_one_integer() {
        assert_eq!(format_num!(42_u32), "42");
        assert_eq!(format_num!(-7_i32), "-7");
    }

    #[test]
    fn push_seq_handles_char_and_str() {
        let mut out = CompactString::new("\x1b[");
        push_seq!(&mut out, 10_u8, ';', 20_u32);
        assert_eq!(out, "\x1b[10;20");
    }
}
