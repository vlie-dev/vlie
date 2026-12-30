//! language-version: 2.1
//! kotlin-compiler: 2.1.10
//! expect: none
//! verdict: kotlinc 2.1.10 accept h=844779a4e8d5a385 INLINE_CLASS_DEPRECATED@6:1
@JvmInline
inline value class Meters(val length: Int)
