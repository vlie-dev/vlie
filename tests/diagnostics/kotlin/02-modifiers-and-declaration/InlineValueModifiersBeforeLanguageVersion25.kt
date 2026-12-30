//! language-version: 2.4
//! tests: K02010 inline-value
//! verdict: kotlinc 2.5.0 reject h=8a314cc3d6d55d08 INCOMPATIBLE_MODIFIERS@5:5 INCOMPATIBLE_MODIFIERS@5:12
@JvmInline
    inline value class Wrapped(val x: Int)
//  ^^^^^^ K02010 inline-value
//         ^^^^^ K02010 inline-value
