// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `serde` `Serialize`/`Deserialize` impls for the model types.
//!
//! Derive handles the closed, field-order types (`Recording`, `Sgr`,
//! `ColorSpec`, `SgrEffect`, `ColorId`, `Charsets`). The impls here are the
//! ones a derive cannot express: strict tagged enums, bitflags-as-bits, the
//! `#[non_exhaustive]` [`Event`], and the validated [`State`].

use alloc::string::String;

use serde::de::VariantAccess;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::event::Event;
use crate::state::State;
use crate::{Charset, CursorStyle, MouseButton, UnderlineStyle};

/// Implements `Serialize`/`Deserialize` for a tagged enum as one `u8` tag.
///
/// Decode is strict: an unknown tag is an error, matching the `non_exhaustive`
/// model (a future variant must not silently round-trip as a wrong value).
macro_rules! impl_serde_tagged {
    ($ty:ty, $($tag:literal => $variant:path),+ $(,)?) => {
        impl Serialize for $ty {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let tag = match *self {
                    $($variant => $tag),+
                };
                serializer.serialize_u8(tag)
            }
        }

        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let tag = u8::deserialize(deserializer)?;
                match tag {
                    $($tag => Ok($variant),)+
                    _ => Err(de::Error::custom("unknown variant")),
                }
            }
        }
    };
}

impl_serde_tagged!(
    Charset,
    0 => Charset::Ascii,
    1 => Charset::Dec,
    2 => Charset::British,
);

impl_serde_tagged!(
    MouseButton,
    0 => MouseButton::Left,
    1 => MouseButton::Middle,
    2 => MouseButton::Right,
    3 => MouseButton::Release,
    32 => MouseButton::Motion,
    35 => MouseButton::MotionNoButton,
    64 => MouseButton::WheelUp,
    65 => MouseButton::WheelDown,
    66 => MouseButton::WheelLeft,
    67 => MouseButton::WheelRight,
);

impl_serde_tagged!(
    UnderlineStyle,
    0 => UnderlineStyle::None,
    1 => UnderlineStyle::Single,
    2 => UnderlineStyle::Double,
    3 => UnderlineStyle::Curly,
    4 => UnderlineStyle::Dotted,
    5 => UnderlineStyle::Dashed,
);

impl_serde_tagged!(
    CursorStyle,
    0 => CursorStyle::None,
    1 => CursorStyle::Block,
    2 => CursorStyle::Underline,
    3 => CursorStyle::Bar,
);

/// Implements `Serialize`/`Deserialize` for a bitflags type as its raw bits,
/// losslessly (unknown bits survive `from_bits_retain`).
macro_rules! impl_serde_bitflags {
    ($($ty:ty => $bits:ty),+ $(,)?) => {
        $(
            impl Serialize for $ty {
                fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                    self.bits().serialize(serializer)
                }
            }

            impl<'de> Deserialize<'de> for $ty {
                fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                    Ok(Self::from_bits_retain(<$bits>::deserialize(deserializer)?))
                }
            }
        )+
    };
}

impl_serde_bitflags!(
    crate::SgrFlags => u16,
    crate::StyleFlags => u8,
    crate::TermFlags => u64,
    crate::KittyFlags => u8,
    crate::MouseTracking => u8,
);

/// Deserializes [`Event`] from its externally tagged wire form (a `u32`
/// variant index then the payload), rejecting unknown tags. [`Event`] derives
/// `Serialize`; the `#[non_exhaustive]` enum needs a manual `Deserialize` to
/// keep that strictness instead of a `#[serde(other)]` fallback.
impl<'de> Deserialize<'de> for Event {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct EventVisitor;

        impl<'de> de::Visitor<'de> for EventVisitor {
            type Value = Event;

            fn expecting(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str("an Event")
            }

            fn visit_enum<A: de::EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
                let (tag, variant) = data.variant::<u32>()?;
                match tag {
                    0 => variant.newtype_variant().map(Event::Print),
                    1 => variant.newtype_variant().map(Event::PrintBytes),
                    2 => variant.newtype_variant().map(Event::Execute),
                    3 => variant.struct_variant(
                        &["params", "sep", "intermediates", "final_byte"],
                        CsiVisitor,
                    ),
                    4 => variant.struct_variant(&["intermediates", "byte"], EscVisitor),
                    5 => variant
                        .struct_variant(&["params", "intermediates", "final_byte"], DcsHookVisitor),
                    6 => variant.newtype_variant().map(Event::DcsPut),
                    7 => {
                        variant.unit_variant()?;
                        Ok(Event::DcsUnhook)
                    }
                    8 => variant.struct_variant(&["params", "bell_terminated"], OscVisitor),
                    _ => Err(de::Error::custom("unknown variant")),
                }
            }
        }

        struct CsiVisitor;

        impl<'de> de::Visitor<'de> for CsiVisitor {
            type Value = Event;

            fn expecting(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str("a CSI dispatch")
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let params =
                    seq.next_element()?.ok_or_else(|| de::Error::invalid_length(0, &self))?;
                let sep = seq.next_element()?.ok_or_else(|| de::Error::invalid_length(1, &self))?;
                let intermediates =
                    seq.next_element()?.ok_or_else(|| de::Error::invalid_length(2, &self))?;
                let final_byte =
                    seq.next_element()?.ok_or_else(|| de::Error::invalid_length(3, &self))?;
                Ok(Event::CsiDispatch { params, sep, intermediates, final_byte })
            }
        }

        struct EscVisitor;

        impl<'de> de::Visitor<'de> for EscVisitor {
            type Value = Event;

            fn expecting(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str("an ESC dispatch")
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let intermediates =
                    seq.next_element()?.ok_or_else(|| de::Error::invalid_length(0, &self))?;
                let byte =
                    seq.next_element()?.ok_or_else(|| de::Error::invalid_length(1, &self))?;
                Ok(Event::EscDispatch { intermediates, byte })
            }
        }

        struct DcsHookVisitor;

        impl<'de> de::Visitor<'de> for DcsHookVisitor {
            type Value = Event;

            fn expecting(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str("a DCS hook")
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let params =
                    seq.next_element()?.ok_or_else(|| de::Error::invalid_length(0, &self))?;
                let intermediates =
                    seq.next_element()?.ok_or_else(|| de::Error::invalid_length(1, &self))?;
                let final_byte =
                    seq.next_element()?.ok_or_else(|| de::Error::invalid_length(2, &self))?;
                Ok(Event::DcsHook { params, intermediates, final_byte })
            }
        }

        struct OscVisitor;

        impl<'de> de::Visitor<'de> for OscVisitor {
            type Value = Event;

            fn expecting(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str("an OSC dispatch")
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let params =
                    seq.next_element()?.ok_or_else(|| de::Error::invalid_length(0, &self))?;
                let bell_terminated =
                    seq.next_element()?.ok_or_else(|| de::Error::invalid_length(1, &self))?;
                Ok(Event::OscDispatch { params, bell_terminated })
            }
        }

        deserializer.deserialize_enum("Event", &[], EventVisitor)
    }
}

/// Deserializes [`State`] and re-validates the cursor offsets, so a corrupt
/// stream cannot produce an inconsistent cursor. `State` derives `Serialize`.
impl<'de> Deserialize<'de> for State {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (text, cursor, line_start) = <(String, usize, usize)>::deserialize(deserializer)?;
        if line_start > cursor || cursor > text.len() {
            return Err(de::Error::custom("invalid cursor offsets"));
        }
        Ok(Self { text, cursor, line_start })
    }
}
