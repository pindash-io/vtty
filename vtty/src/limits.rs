// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Single source of truth for the parser's resource limits.
//!
//! These bounds are the code-side counterpart of the "Resource limits" table
//! in `ARCHITECTURE.md`. Keeping them in one module, rather than scattered
//! across `parser.rs` and `utf8.rs`, means the two cannot drift apart. Each
//! constant documents why the bound exists and what happens when it is
//! exceeded.

/// Maximum buffered OSC payload, in bytes.
///
/// A hostile program can otherwise stream a gigabyte into `ESC ] … ST` and
/// OOM the parser. 1 MiB comfortably fits the largest real OSC (`OSC 52`
/// clipboard ≈ 128 KiB). On overflow the whole OSC is discarded.
///
/// This is the default for [`Parser`](crate::Parser)'s `OSC_CAP` const
/// generic; override it to tune the cap per parser.
pub const MAX_OSC_PAYLOAD: usize = 1_048_576;

/// Default SIMD transcode buffer size, in code points.
///
/// A 64-byte block emits at most 54 code points; the buffer is zeroed once
/// per parser and reused across windows, so a value holding several blocks is
/// free.
///
/// This is the default for [`Parser`](crate::Parser)'s `BATCH` const generic;
/// override it to tune the buffer per parser.
/// Default SIMD transcode buffer size, in code points.
///
/// The buffer is zeroed once per parser and reused across windows, so the
/// value only changes how many 64-byte blocks one transcode pass covers:
/// one block on aarch64, several on x86, and a few elsewhere.
///
/// This is the default for [`Parser`](crate::Parser)'s `BATCH` const generic;
/// override it to tune the buffer per parser.
pub const DEFAULT_BATCH: usize = cfg_select! {
    any(target_arch = "x86", target_arch = "x86_64") => 512,
    target_arch = "aarch64" => 76,
    _ => 256,
};

/// Maximum number of OSC parameters; extras are dropped.
pub(crate) const MAX_OSC_PARAMS: usize = 16;

/// Maximum number of CSI/DCS parameters; extras are dropped.
pub(crate) const MAX_PARAM_COUNT: usize = 32;

/// Maximum CSI/DCS parameter value.
///
/// DEC's 16-bit range plus the `-1` sentinel.
pub(crate) const MAX_PARAM_VALUE: i32 = 65535;

/// Maximum CSI/DCS intermediates; DEC caps them at two, extras are dropped.
pub(crate) const MAX_INTERMEDIATES: usize = 2;

/// Maximum UTF-8 continuation bytes; a code point is at most four (see
/// `ARCHITECTURE.md`).
pub(crate) const MAX_UTF8_CONTINUATIONS: usize = 3;

/// Maximum SIMD UTF-8 decode window, in bytes.
///
/// The window is additionally capped at the next `ESC` (a safe boundary that
/// must reach the escape state rather than be dispatched as `execute`) and at
/// a code-point boundary.
#[cfg(any(feature = "simd", test))]
pub(crate) const SIMD_UTF8_CHUNK: usize = 4096;

#[cfg(test)]
mod tests {
    use alloc::string::String;

    use super::*;

    /// The `ARCHITECTURE.md` "Resource limits" table must match this module.
    /// Every value
    /// is derived from a constant here.
    #[test]
    fn resource_limits_match_architecture_table() {
        let doc = include_str!("../ARCHITECTURE.md");

        assert_limit(doc, "OSC payload", &format_mib(MAX_OSC_PAYLOAD));
        assert_limit(doc, "OSC params", &alloc::format!("{}", MAX_OSC_PARAMS));
        assert_limit(
            doc,
            "CSI/DCS params",
            &alloc::format!("{}", MAX_PARAM_COUNT),
        );
        assert_limit(
            doc,
            "intermediates",
            &alloc::format!("{}", MAX_INTERMEDIATES),
        );
        assert_limit(
            doc,
            "UTF-8 partial",
            &alloc::format!("{} bytes", MAX_UTF8_CONTINUATIONS + 1),
        );
        assert_limit(
            doc,
            "SIMD UTF-8 window",
            &alloc::format!("{} bytes, capped at `ESC`", SIMD_UTF8_CHUNK),
        );
    }

    /// Assert the "limit" cell for `resource` equals `expected`.
    fn assert_limit(doc: &str, resource: &str, expected: &str) {
        assert_eq!(
            limit_cell(doc, resource),
            Some(expected),
            "`{resource}` limit in ARCHITECTURE.md drifted from (or is missing in) limits.rs",
        );
    }

    /// Extract the "limit" column cell for `resource` from the markdown table.
    fn limit_cell<'a>(doc: &'a str, resource: &str) -> Option<&'a str> {
        for line in doc.lines() {
            let line = line.trim_start();
            if !line.starts_with('|') {
                continue;
            }
            let mut cells = line.split('|');
            let _ = cells.next(); // empty cell before the leading `|`
            let name = cells.next()?.trim();
            let limit = cells.next()?.trim();
            if name == resource {
                return Some(limit);
            }
        }
        None
    }

    /// Format a byte count the way the table does (`1 MiB`).
    fn format_mib(bytes: usize) -> String {
        alloc::format!("{} MiB", bytes / (1 << 20))
    }
}
