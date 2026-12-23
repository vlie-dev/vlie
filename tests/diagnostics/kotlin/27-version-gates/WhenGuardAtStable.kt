//! language-version: 2.2
//! expect: none
fun guarded(x: Any) = when (x) {
    is String if x.length > 0 -> 1
    else -> 0
}
