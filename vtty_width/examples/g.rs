// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Grapheme-cluster-boundary probe.
//!
//! Prints the GCB class for ZWJ-joined emoji and Tibetan combining chars.

use vtty_width::Properties;

fn main() {
    for c in ['👨', '👩', '\u{200d}', 'ำ', 'า', '.', '่', 'ท'] {
        println!(
            "{:?} U+{:04X} gcb={:?}",
            c,
            c as u32,
            Properties::get(c).gcb()
        );
    }
}
