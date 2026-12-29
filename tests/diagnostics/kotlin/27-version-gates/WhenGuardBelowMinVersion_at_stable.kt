//! tests: K27005 at-stable
//! language-version: 2.2
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f8be14128ef436c2
fun guarded(x: Any) = when (x) {
    is String if x.length > 0 -> 1
    else -> 0
}
