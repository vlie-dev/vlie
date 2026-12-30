//! tests: K27005 unguarded-when
//! language-version: 2.1
//! expect: none
//! verdict: kotlinc 2.4.21 accept h=87a735818de2a185
fun f(x: Any) = when (x) { is String -> 1; else -> 0 }
