// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Callback interface the byte parser dispatches to.
//!
//! Each method matches an action in the [DEC parser state diagram]: `print`,
//! `execute`, `esc_dispatch`, `csi_dispatch`, `hook`/`put`/`unhook`,
//! `osc_dispatch`.
//!
//! [DEC parser state diagram]: https://vt100.net/emu/dec_ansi_parser

/// A sink for the byte parser's decoded output.
///
/// Every method has a no-op default, so a sink overrides only the callbacks it
/// needs. [`Event`](crate::Event) is the owned alternative: `parse_events`
/// returns a `Vec<Event>` instead of calling back.
///
/// # Fused callbacks
///
/// Four callbacks carry a statement and the printable run after it, so a screen
/// can apply both in one pass: [`print_line`](Perform::print_line) and
/// [`print_crlf_line`](Perform::print_crlf_line) with the line ending,
/// [`print_cup`](Perform::print_cup) with a CUP/HVP position, and
/// [`print_sgr`](Perform::print_sgr) with an SGR.
///
/// The defaults delegate to [`print_bytes`](Perform::print_bytes),
/// [`execute`](Perform::execute) and [`csi_dispatch`](Perform::csi_dispatch);
/// override them to render the fused form.
///
/// # Examples
///
/// ```
/// use vtty_core::Perform;
///
/// struct Screen;
///
/// impl Perform for Screen {
///     fn print_bytes(&mut self, _s: &[u8]) {}
///     fn execute(&mut self, _byte: u8) {}
///     fn csi_dispatch(
///         &mut self,
///         _params: &[i32],
///         _sep: u16,
///         _intermediates: &[u8],
///         _final_byte: u8,
///     ) {}
/// }
///
/// let mut screen = Screen;
/// screen.print_bytes(b"hello");
/// screen.execute(b'\n');
/// // The fused defaults delegate to the callbacks above:
/// screen.print_line(b"world");
/// screen.print_cup(&[3, 7], b'H', b"x");
/// ```
pub trait Perform {
    /// One printable non-ASCII code point, already UTF-8 decoded.
    ///
    /// Printable ASCII never arrives here; it goes through
    /// [`print_bytes`](Perform::print_bytes). Ignored by default.
    fn print(&mut self, _c: char) {}

    /// A contiguous printable ASCII run (`0x20..=0x7e`), the bulk hot path.
    ///
    /// Valid UTF-8 by construction, so it needs no re-validation. Ignored by
    /// default.
    fn print_bytes(&mut self, _s: &[u8]) {}

    /// A run of pre-decoded printable code points.
    ///
    /// Defaults to [`print`](Perform::print) per code point.
    fn print_codepoints(&mut self, codepoints: &[u32]) {
        for &cp in codepoints {
            let c = char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER);
            self.print(c);
        }
    }

    /// A contiguous run of validated UTF-8, ASCII and multi-byte mixed.
    ///
    /// Defaults to [`print`](Perform::print) per decoded code point.
    fn print_utf8(&mut self, valid_utf8: &[u8]) {
        for c in valid_utf8
            .utf8_chunks()
            .flat_map(|chunk| chunk.valid().chars())
        {
            self.print(c);
        }
    }

    /// One C0/C1 control byte (`\n`, `\t`, `\x1b`, …). Ignored by default.
    fn execute(&mut self, _byte: u8) {}

    /// A printable ASCII run followed by a bare `\n`.
    ///
    /// Defaults to [`print_bytes`](Perform::print_bytes) then
    /// [`execute`](Perform::execute).
    fn print_line(&mut self, s: &[u8]) {
        self.print_bytes(s);
        self.execute(b'\n');
    }

    /// A printable ASCII run followed by `\r\n`.
    ///
    /// Defaults to [`print_bytes`](Perform::print_bytes), then `\r` and `\n`.
    fn print_crlf_line(&mut self, s: &[u8]) {
        self.print_bytes(s);
        self.execute(b'\r');
        self.execute(b'\n');
    }

    /// A CUP/HVP position (`CSI r;c H`/`f`) and the printable run after it.
    ///
    /// Defaults to [`csi_dispatch`](Perform::csi_dispatch) then
    /// [`print_bytes`](Perform::print_bytes).
    fn print_cup(&mut self, params: &[i32], final_byte: u8, bytes: &[u8]) {
        self.csi_dispatch(params, 0, &[], final_byte);
        self.print_bytes(bytes);
    }

    /// An SGR (`CSI … m`) and the printable run after it.
    ///
    /// Defaults to [`csi_dispatch`](Perform::csi_dispatch) then
    /// [`print_bytes`](Perform::print_bytes).
    fn print_sgr(&mut self, params: &[i32], bytes: &[u8]) {
        self.csi_dispatch(params, 0, &[], b'm');
        self.print_bytes(bytes);
    }

    /// A complete CSI.
    ///
    /// Its final byte, parameters, intermediates and `sep`.
    ///
    /// Parameters are `i32`, clamped to `0..=65535`; an empty colon parameter
    /// is the `-1` sentinel. Intermediates hold private markers (`?`, `>`, `=`,
    /// `<`) plus `0x20..=0x2f`. `sep` marks colon-separated parameters: bit `i`
    /// set means parameter `i` was followed by `:` (`4:2`, not `4;2`). Ignored
    /// by default.
    fn csi_dispatch(&mut self, _params: &[i32], _sep: u16, _intermediates: &[u8], _final_byte: u8) {
    }

    /// An escape sequence's final byte, with its intermediates. Ignored by
    /// default.
    fn esc_dispatch(&mut self, _intermediates: &[u8], _byte: u8) {}

    /// A device-control string header.
    ///
    /// Parameters, intermediates, final byte.
    ///
    /// The parameters follow [`csi_dispatch`](Perform::csi_dispatch)'s
    /// convention. Ignored by default.
    fn hook(&mut self, _params: &[i32], _intermediates: &[u8], _final_byte: u8) {}

    /// One raw DCS payload byte, not necessarily UTF-8. Ignored by default.
    fn put(&mut self, _byte: u8) {}

    /// A contiguous raw DCS payload run.
    ///
    /// Defaults to [`put`](Perform::put) per byte; cross-byte decoders (sixel)
    /// override it.
    fn put_slice(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.put(byte);
        }
    }

    /// The device-control string ended. Ignored by default.
    fn unhook(&mut self) {}

    /// A complete operating-system command, its parameters split on `;`.
    ///
    /// `bell_terminated` is `true` when BEL ended the string rather than `ST`.
    /// Ignored by default.
    fn osc_dispatch(&mut self, _params: &[&[u8]], _bell_terminated: bool) {}
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    /// Records the leaf callbacks so the delegating defaults are observable.
    #[derive(Default)]
    struct Recorder {
        printed: String,
        executed: Vec<u8>,
        put_bytes: Vec<u8>,
    }

    impl Perform for Recorder {
        fn print(&mut self, c: char) {
            self.printed.push(c);
        }

        fn print_bytes(&mut self, s: &[u8]) {
            self.printed.extend(s.iter().map(|&b| b as char));
        }

        fn execute(&mut self, b: u8) {
            self.executed.push(b);
        }

        fn put(&mut self, b: u8) {
            self.put_bytes.push(b);
        }
    }

    /// An empty sink.
    ///
    /// Exercises every no-op default body directly.
    struct Noop;

    impl Perform for Noop {}

    #[test]
    fn print_codepoints_defaults_to_per_codepoint_print() {
        let mut r = Recorder::default();
        r.print_codepoints(&[0x41, 0x1F600, 0x110000]);
        assert_eq!(r.printed, "A\u{1F600}\u{FFFD}");
    }

    #[test]
    fn print_utf8_defaults_to_per_codepoint_print() {
        let mut r = Recorder::default();
        r.print_utf8("A\u{4e2d}\u{1F680}".as_bytes());
        assert_eq!(r.printed, "A\u{4e2d}\u{1F680}");
    }

    #[test]
    fn print_line_defaults_to_bytes_then_lf() {
        let mut r = Recorder::default();
        r.print_line(b"hi");
        assert_eq!(r.printed, "hi");
        assert_eq!(r.executed, vec![b'\n']);
    }

    #[test]
    fn print_crlf_line_defaults_to_bytes_then_cr_lf() {
        let mut r = Recorder::default();
        r.print_crlf_line(b"hi");
        assert_eq!(r.printed, "hi");
        assert_eq!(r.executed, vec![b'\r', b'\n']);
    }

    #[test]
    fn put_slice_defaults_to_per_byte_put() {
        let mut r = Recorder::default();
        r.put_slice(&[1, 2, 3]);
        assert_eq!(r.put_bytes, vec![1, 2, 3]);
    }

    #[test]
    fn noop_defaults_run_without_panicking() {
        let mut n = Noop;
        n.print('x');
        n.print_bytes(b"hi");
        n.print_utf8("A\u{4e2d}".as_bytes());
        n.execute(b'\n');
        n.put(7);
        n.csi_dispatch(&[1, 0], 0, b"?", b'm');
        n.esc_dispatch(b"", b'7');
        n.hook(&[0], b"", b'q');
        n.unhook();
        n.osc_dispatch(&[b"0", b"hello"], true);
    }
}
