// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `OSC 7501` Program Status Protocol codec and `Perform` hook.
//!
//! The optional `OSC 7501` extension: the [`ProgramStatus`] codec (parse and
//! encode) and the [`PerformProgramStatus`] hook, which a
//! [`vtty_core::Perform`] sink implements to receive typed reports instead of
//! parsing the escape sequence itself.
//!
//! ## Usage
//!
//! ```
//! use vtty_status::ProgramStatus;
//!
//! let status = ProgramStatus::parse(b"state=working:progress=42").unwrap();
//! assert_eq!(status.progress, Some(42));
//!
//! let mut seq = Vec::new();
//! status.write_osc(&mut seq);
//! assert!(seq.starts_with(b"\x1b]7501;"));
//! ```
//! Spec: <https://www.superlogical.com/rex/docs/build/program-status>.
#![forbid(unsafe_code)]
#![no_std]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![warn(missing_debug_implementations)]
#![deny(missing_docs)]

extern crate alloc;

mod status;

pub use status::{PerformProgramStatus, ProgramStatus, StatusKind, StatusState};
