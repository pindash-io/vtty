// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `serde` `Serialize`/`Deserialize` impls for the status types.
//!
//! [`ProgramStatus`] derives; the two `#[non_exhaustive]` tagged enums get
//! strict one-byte-tag impls so an unknown tag is an error, not a fallback.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::{StatusKind, StatusState};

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
    StatusState,
    0 => StatusState::Idle,
    1 => StatusState::Working,
    2 => StatusState::Done,
    3 => StatusState::Blocked,
    4 => StatusState::Error,
    5 => StatusState::Clear,
);

impl_serde_tagged!(
    StatusKind,
    0 => StatusKind::Permission,
    1 => StatusKind::Question,
    2 => StatusKind::Auth,
);
