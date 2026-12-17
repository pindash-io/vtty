import Lake
open Lake DSL

package vttySimdLean

@[default_target]
lean_lib Simd where
  roots := #[`Simd.Swar, `Simd.Simd]
