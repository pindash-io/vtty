// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Grapheme-cluster-boundary classes.

use crate::Gcb;

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn gcb_classes_for_emoji_zwj_and_combining_marks() {
    assert_eq!(Gcb::get('👨'), Gcb::ExtPict);
    assert_eq!(Gcb::get('\u{200D}'), Gcb::ZWJ);
    // Thai Sara Am (U+0E33) is a spacing mark; the tone mark (U+0E48) extends.
    assert_eq!(Gcb::get('\u{0E33}'), Gcb::SpacingMark);
    assert_eq!(Gcb::get('\u{0E48}'), Gcb::Extend);
    assert_eq!(Gcb::get('.'), Gcb::Other);
}
