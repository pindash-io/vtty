/-
Copyright © Fangdun Tsai <fundon@pindash.io>
SPDX-License-Identifier: Apache-2.0 OR MIT
-/

import Lake
open Lake DSL

package proofs

@[default_target]
lean_lib Simd where
  roots := #[`Simd.Swar, `Simd.Lanes]

@[default_target]
lean_lib Width
