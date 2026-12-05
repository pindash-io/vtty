// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tibetan width comparison against the `unicode-width` crate.

fn main() {
    for c in ['ྒ', 'ེ', 'ོ', 'ི', '་', 'ཤ', 'ས', '།'] {
        let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        println!("U+{:04X} {:?} unicode_width={w}", c as u32, c);
    }
}
