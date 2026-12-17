// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden cross-check data for the Lean model in `SimdGolden.lean`.
//!
//! Prints the first-hit index of every public scanner over a fixed set of
//! 8-byte words, as one flat `Vec<usize>` (non-printable, non-ASCII,
//! non-plain-ASCII, OSC boundary, DCS boundary — per word, in order).
//!
//! The Lean module computes the same numbers from the SWAR masks, so the two
//! outputs must be byte-identical:
//!
//! ```bash
//! cargo run --example golden -p vtty_simd --quiet > /tmp/golden.rs.txt
//! lake env lean SimdGolden.lean > /tmp/golden.lean.txt   # from the proofs directory
//! diff <(tr -d '[:space:]' < /tmp/golden.rs.txt) <(tr -d '[:space:]' < /tmp/golden.lean.txt)
//! ```
//!
//! Words are chosen so bytes 0..1 are clean: the scan then reaches
//! `first_where`, which exercises the SWAR masks (not the `first_stop_01`
//! scalar fast path).

use vtty_simd::Scanner;

fn main() {
    // Each word is 8 bytes; the interesting byte sits at lane 2 so the mask
    // path runs, plus a couple of borrow-edge and fuzz cases.
    let cases: &[[u8; 8]] = &[
        [0x20; 8],                                        // all spaces: no hit
        [0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0x7f], // DEL at lane 7
        [0x20, 0x20, 0x31, 0x20, 0x20, 0x20, 0x20, 0x20], // '1' at lane 2
        [0x20, 0x20, 0x23, 0x20, 0x20, 0x20, 0x20, 0x20], // '#' at lane 2
        [0x20, 0x20, 0x2a, 0x20, 0x20, 0x20, 0x20, 0x20], // '*' at lane 2
        [0x20, 0x20, 0x80, 0x20, 0x20, 0x20, 0x20, 0x20], // high-bit at lane 2
        [0x20, 0x20, 0x3b, 0x20, 0x20, 0x20, 0x20, 0x20], // ';' at lane 2
        [0x20, 0x20, 0x18, 0x20, 0x20, 0x20, 0x20, 0x20], // CAN at lane 2
        [0x20, 0x20, 0x1a, 0x20, 0x20, 0x20, 0x20, 0x20], // SUB at lane 2
        [0x20, 0x20, 0x1b, 0x20, 0x20, 0x20, 0x20, 0x20], // ESC at lane 2
        [0x01, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20], // control + space (borrow)
        [0x19, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x13], // EM CAN … (fuzz pattern)
    ];
    let scanner = Scanner::new();
    let mut out = Vec::with_capacity(cases.len() * 5);
    for w in cases {
        out.push(scanner.first_non_printable_ascii(w));
        out.push(scanner.first_non_ascii(w));
        out.push(scanner.first_non_plain_ascii(w));
        out.push(scanner.first_osc_boundary(w));
        out.push(scanner.first_dcs_boundary(w));
    }
    println!("{out:?}");
}
