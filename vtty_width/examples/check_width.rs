// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tibetan cell-width probe.
//!
//! Prints `cell_widths` for a Tibetan sentence: the tsek (`་`) and the vowel
//! signs are zero-width marks, so the cell count stays well below the char
//! count.

fn main() {
    let s = "ཤེལ་སྒོ་ཟ་ནས་ང་ན་གི་མ་རེད།";
    let widths = vtty_width::cell_widths(s);
    let total: usize = widths.iter().sum();
    println!(
        "chars={} cells={total} widths={widths:?}",
        s.chars().count()
    );
    for (c, w) in s.chars().zip(&widths) {
        println!("  U+{:04X} {:?} w={w}", c as u32, c);
    }
}
