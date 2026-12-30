//! language-version: 2.5
//! expect: none
//! tests: K02010 inline-value-from-2.5
//! verdict: kotlinc 2.5.0 accept h=d12dab0d09349ae3
@JvmInline
inline value class Wrapped(val x: Int)
