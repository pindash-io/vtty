// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Quick A/B: packtab vs `trie` lookup, timed end-to-end through
//! `cell_width`/`cell_widths`. Run with and without `--features trie`.

use std::hint::black_box;
use std::time::Instant;

use vtty_width::{cell_width, cell_widths};

fn time(name: &str, f: impl Fn() -> usize) {
    let start = Instant::now();
    let mut sum = 0_usize;
    for _ in 0..20 {
        sum = sum.wrapping_add(black_box(f()));
    }
    let elapsed = start.elapsed();
    println!("{name:24} {elapsed:?}  (checksum {sum:x})");
}

fn main() {
    // The raw lookup: every BMP char (misses ASCII/CJK/PUA/emoji fast paths
    // for the combining/format/misc blocks).
    time("cell_width BMP x20", || {
        (0..=0xFFFF_u32)
            .filter_map(char::from_u32)
            .map(|c| cell_width(c).unwrap_or(0))
            .sum()
    });

    // Combining-heavy: a run of combining marks (the `combining` case).
    let combining = "\u{0301}\u{0320}\u{0308}\u{0316}\u{0331}".repeat(2000);
    time("cell_widths combining", || {
        cell_widths(&combining).iter().sum()
    });

    // Mixed: ASCII + CJK + emoji + combining.
    let mixed = "中ab👍🏽e\u{301}\u{1F680} ".repeat(1000);
    time("cell_widths mixed", || cell_widths(&mixed).iter().sum());
}
