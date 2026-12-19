// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The packed `Properties` bit layout, shared by the baked-table generator
// (`build.rs`) and the `Properties` accessors so the two cannot drift.
//
// Included (not a normal module); it has no dependencies.

// Bit layout: 0-3 emoji flags, 4-5 display width, 6 EAW Ambiguous,
// 7-10 grapheme cluster break symbol, 11-12 folded Insc.
const EMOJI: u16 = 1 << 0;
const EMOJI_PRESENTATION: u16 = 1 << 1;
const EMOJI_MODIFIER: u16 = 1 << 2;
const MODIFIER_BASE: u16 = 1 << 3;
const WIDTH_SHIFT: u16 = 4;
// Only the `Properties` accessors consume the masks.
#[allow(dead_code, reason = "only the Properties accessors consume the masks")]
const WIDTH_MASK: u16 = 0b11;
const AMBIGUOUS: u16 = 1 << 6;
const GCB_SHIFT: u16 = 7;
#[allow(dead_code, reason = "only the Properties accessors consume the masks")]
const GCB_MASK: u16 = 0b1111;
const INSC_SHIFT: u16 = 11;
#[allow(dead_code, reason = "only the Properties accessors consume the masks")]
const INSC_MASK: u16 = 0b11;
