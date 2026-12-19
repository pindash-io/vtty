// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Zero-allocation, panic-free DEC VT500 parser with SIMD scanning,
//! UTF-8 decoding, and `no_std` support.
//!
//! `vtty` turns bytes into typed events via the `Perform` callback trait and
//! re-exports the terminal model types (`ColorId`, `SgrFlags`, `Charset`, …)
//! from `vtty_core`. The companion `vtty_codec` crate provides the compact
//! `postcard`-based binary codec (serde `Serialize`/`Deserialize`) for the
//! owned types.
//!
//! The parser implements the DEC VT500 state machine from Paul Flo Williams'
//! [A parser for DEC's ANSI-compatible video terminals].
//!
//! [A parser for DEC's ANSI-compatible video terminals]: https://vt100.net/emu/dec_ansi_parser
//!
//! ## Features
//!
//! - **`no_std`**: the crate is `#![no_std]`; no `std` dependency.
//! - **Safety**: `#![forbid(unsafe_code)]`; no `unwrap`/`expect`/`panic` on any
//!   runtime path.
//! - **Zero-allocation**: bulk `print_bytes` / `print_codepoints` and coalesced
//!   `print_sgr`/`print_cup`/`print_line` callbacks; inline state plus one
//!   bounded `OSC` payload buffer.
//! - **SIMD**: `simd` (default) enables boundary scanning and UTF-8 validation
//!   (SSE4.2/SSE2/NEON via `fearless_simd`); `simd_transcode` adds the SIMD
//!   UTF-8 to UTF-32 path.
//! - **UTF-8**: maximal-subpart substitution, 8-bit C1 controls, and
//!   cross-chunk split code point/sequence state.
//! - **Replies**: `reply` (default) formats DECRQSS/DECRQM/XTGETTCAP
//!   answers; `termcap` adds the `Cap`/`CapValue` table; `status` adds the
//!   `OSC 7501` codec.
//!
//! ## Fused callbacks
//!
//! - [`print_line`](Perform::print_line): a printable ASCII run plus a bare
//!   `\n`.
//! - [`print_crlf_line`](Perform::print_crlf_line): a printable ASCII run plus
//!   `\r\n`.
//! - [`print_cup`](Perform::print_cup): a CUP/HVP position (`CSI r;c H`/`f`)
//!   plus the printable run after it.
//!
//! Override them when the fused form renders differently from the split one.
//!
//! ## Usage
//!
//! ```rust
//! use vtty::{Parser, Perform};
//!
//! struct Screen;
//!
//! impl Perform for Screen {
//!     fn print_bytes(&mut self, _s: &[u8]) { /* printable ASCII run */ }
//!     fn print(&mut self, _c: char) { /* non-ASCII code point */ }
//!     fn execute(&mut self, _b: u8) { /* \n \t \x1b … */ }
//!     fn csi_dispatch(&mut self, _params: &[i32], _sep: u16, _intermediates: &[u8], _final_byte: u8) {
//!         /* CSI Ps ; Ps final */
//!     }
//!     fn osc_dispatch(&mut self, _params: &[&[u8]], _bell: bool) { /* OSC */ }
//! }
//!
//! let mut screen = Screen;
//! let mut parser = Parser::new();
//! parser.advance(&mut screen, b"\x1b[1;31mhello\x1b[0m");
//! ```
//!
//! ## Test
//!
//! ```bash
//! cargo test -p vtty
//! cargo test -p vtty --test vt_differential -- --nocapture     # parity vs vte
//! cargo test -p vtty --test vt_differential_rio -- --nocapture # parity vs rio-vt
//! ```

#![forbid(unsafe_code)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![no_std]
#![expect(
    clippy::cast_possible_truncation,
    reason = "Terminal cell/pixel math truncates to fixed-size types where the range is known-safe"
)]
// The parser must never panic on untrusted input (a malformed PTY stream is
// normal, not exceptional). These lints keep `unwrap`/`expect`/`panic` out.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![warn(missing_debug_implementations)]
#![deny(missing_docs)]

extern crate alloc;

#[cfg(test)]
extern crate std;

mod limits;
mod parser;
mod table;
mod utf8;

pub use limits::{DEFAULT_BATCH, MAX_OSC_PAYLOAD};
pub use parser::Parser;
pub use vtty_core::*;
pub use vtty_simd::Scanner;
#[cfg(feature = "status")]
#[cfg_attr(docsrs, doc(cfg(feature = "status")))]
pub use vtty_status::*;

/// Compile-time guarantee.
///
/// The parser is `Send` + `Sync` (no interior mutability), so it can be owned
/// by a dedicated input thread.
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Parser>();
};

/// Parser, [`Perform`], and model types. Free functions stay explicit.
pub mod prelude {
    #[cfg(feature = "reply")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reply")))]
    pub use crate::Reply;
    #[cfg(feature = "termcap")]
    #[cfg_attr(docsrs, doc(cfg(feature = "termcap")))]
    pub use crate::{Cap, CapValue};
    pub use crate::{
        Charset, Charsets, ColorId, ColorSpec, ConformanceLevel, CursorStyle, DEFAULT_BG_ID,
        DEFAULT_FG_ID, Event, Key, KeyEncoding, KeyEventKind, KeyLocation, KeyModes, KeySpec,
        KittyFlags, Modifiers, MouseButton, MouseTracking, Parser, Perform, Recording, Scs, Sgr,
        SgrEffect, SgrFlags, State, StyleFlags, TermFlags, UnderlineStyle,
    };
    #[cfg(feature = "status")]
    #[cfg_attr(docsrs, doc(cfg(feature = "status")))]
    pub use crate::{PerformProgramStatus, ProgramStatus, StatusKind, StatusState};
}

/// Repository docs mirrored onto docs.rs.
#[allow(
    clippy::doc_markdown,
    reason = "embedded repository markdown uses plain-table identifiers, not Rust items"
)]
pub mod _documentation {
    #[doc = include_str!("../ARCHITECTURE.md")]
    pub mod architecture {}
    #[doc = include_str!("../CONFORMANCE.md")]
    pub mod conformance {}
    #[doc = include_str!("../CHANGELOG.md")]
    pub mod changelog {}
}
