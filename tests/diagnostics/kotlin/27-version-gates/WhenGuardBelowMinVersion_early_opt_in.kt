//! tests: K27005 early-opt-in
//! language-version: 2.1
//! options: -Xwhen-guards
//! expect: none
//! verdict: kotlinc 2.4.21 accept h=7142b9aaea8c50b6
fun guarded(x: Any) = when (x) {
    is String if x.length > 0 -> 1
    else -> 0
}
