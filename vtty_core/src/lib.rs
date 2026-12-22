// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Perform` contract, terminal model types and the `State` sink.
//!
//! Every `vtty` crate speaks these types: the [`Perform`] callback contract a
//! parser dispatches into, the owned [`Event`]/[`Recording`] mirror of it, the
//! model enums and bitflags (`ColorId`, `SgrFlags`, `Charset`, `TermFlags`,
//! `KittyFlags`, `MouseButton`, …), the reply formatters, and the reference
//! byte-cursor [`State`] sink.
//!
//! There is no parser here: `vtty` supplies that.
//!
//! ## Features
//!
//! - `reply`: DECRQSS/DECRQM/XTGETTCAP answer formatting (`Reply`).
//! - `termcap`: XTGETTCAP terminfo capability table (`Cap`/`CapValue`);
//!   implies `reply`.
//!
//! ## Usage
//!
//! [`Recording`] is a [`Perform`] sink that keeps the events instead of drawing
//! them:
//!
//! ```
//! use vtty_core::{Event, Perform, Recording};
//!
//! let mut rec = Recording::default();
//! rec.print_bytes(b"hi");
//! rec.execute(b'\n');
//!
//! assert_eq!(
//!     rec.events,
//!     vec![Event::PrintBytes(b"hi".to_vec()), Event::Execute(b'\n')],
//! );
//! ```
//!
//! ## Stability
//!
//! `#[non_exhaustive]` marks enums that mirror a still-growing external
//! vocabulary, so a future variant cannot break a downstream `match` in
//! silence. Closed sets such as [`ColorSpec`] and [`SgrEffect`] stay
//! exhaustive. Types with public fields stay constructible by struct
//! literal, so they are never `#[non_exhaustive]`.
#![no_std]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![warn(missing_debug_implementations)]
#![expect(
    clippy::cast_possible_truncation,
    reason = "terminal model types use fixed-size casts where the range is known-safe"
)]
#![warn(rustdoc::unescaped_backticks)]

extern crate alloc;

pub use const_hex;

mod charset;
mod color;
mod conformance;
mod event;
mod format;
#[doc(hidden)]
pub use format::AppendPart;
mod keyboard;
mod mode;
mod mouse;
mod perform;
#[cfg(feature = "reply")]
mod reply;
#[cfg(feature = "serde")]
mod serde;
mod state;
mod style;
#[cfg(feature = "termcap")]
mod termcap;

pub use charset::{Charset, Charsets, Scs};
pub use color::{
    ColorId, DEFAULT_BG_ID, DEFAULT_FG_ID, blend_faint, format_osc_background,
    format_osc_color_reply, format_osc_palette_reply, hex_to_rgb_array, hex_to_rgba,
    hex_to_rgba_array, hex_to_rgba_u32, indexed_rgb, osc_to_rgba_u32, parse_hex_to_rgba_array,
    rgb_spec, rgb_to_u32, rgba_to_u32, u32_to_array, u32_to_rgba,
};
pub use conformance::ConformanceLevel;
pub use event::{Event, Recording, param_colon_sep, set_param_colon_sep};
pub use keyboard::{
    Key, KeyEncoding, KeyEventKind, KeyLocation, KeyModes, KeySpec, KittyFlags, Modifiers,
    encode_key, legacy_ctrl,
};
pub use mode::TermFlags;
pub use mouse::{MouseButton, MouseTracking};
pub use perform::Perform;
#[cfg(feature = "reply")]
#[cfg_attr(docsrs, doc(cfg(feature = "reply")))]
pub use reply::Reply;
pub use state::State;
pub use style::{
    ColorSpec, CursorStyle, Effects, Sgr, SgrEffect, SgrFlags, StyleFlags, UnderlineStyle,
    parse_effects, parse_extended, single_code, single_effect, two_simple_effects,
};
#[cfg(feature = "termcap")]
#[cfg_attr(docsrs, doc(cfg(feature = "termcap")))]
pub use termcap::{Cap, CapValue};

/// Compile-time `Send` + `Sync` check for the owned event types and sink.
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Event>();
    assert_send_sync::<Recording>();
    assert_send_sync::<State>();
};
