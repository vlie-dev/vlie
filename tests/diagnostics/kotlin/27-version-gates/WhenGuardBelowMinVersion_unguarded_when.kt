//! tests: K27005 unguarded-when
//! language-version: 2.1
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1732a6e50af6efed
fun f(x: Any) = when (x) { is String -> 1; else -> 0 }
