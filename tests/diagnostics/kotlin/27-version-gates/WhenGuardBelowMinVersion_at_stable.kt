//! tests: K27005 at-stable
//! language-version: 2.2
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=8cde8ee56b010ecb
fun guarded(x: Any) = when (x) {
    is String if x.length > 0 -> 1
    else -> 0
}
