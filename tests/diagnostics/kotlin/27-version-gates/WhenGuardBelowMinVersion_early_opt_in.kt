//! tests: K27005 early-opt-in
//! language-version: 2.1
//! options: -Xwhen-guards
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=7754bbcff4749581
fun guarded(x: Any) = when (x) {
    is String if x.length > 0 -> 1
    else -> 0
}
