// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `OSC 7501` Program Status Protocol codec and `Perform` hook.
//!
//! The optional `OSC 7501` extension: the [`ProgramStatus`] codec (parse and encode)
//! and the [`PerformProgramStatus`] hook, which a [`vtty_core::Perform`] sink
//! implements to receive typed reports instead of parsing the escape sequence itself.
//!
//! ## Usage
//!
//! ```
//! use vtty_status::ProgramStatus;
//!
//! let status = ProgramStatus::parse(b"state=working:progress=75").unwrap();
//! assert_eq!(status.progress, Some(75));
//!
//! let mut seq = Vec::new();
//! status.write_osc(&mut seq);
//! assert!(seq.starts_with(b"\x1b]7501;"));
//! ```
//!
//! A `Perform` sink receives typed reports through [`PerformProgramStatus`]:
//!
//! ```
//! use vtty_core::Perform;
//! use vtty_status::{PerformProgramStatus, ProgramStatus};
//!
//! struct Screen;
//!
//! impl Perform for Screen {}
//!
//! impl PerformProgramStatus for Screen {
//!     fn program_status(&mut self, _status: ProgramStatus) {
//!         // OSC 7501 state arrived.
//!     }
//! }
//! ```
//!
//! Spec: <https://www.superlogical.com/rex/docs/build/program-status>.
#![forbid(unsafe_code)]
#![no_std]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![warn(missing_debug_implementations)]
#![deny(missing_docs)]
#![warn(rustdoc::unescaped_backticks)]

extern crate alloc;

#[cfg(feature = "serde")]
mod serde;
mod status;

pub use status::{PerformProgramStatus, ProgramStatus, StatusKind, StatusState};
