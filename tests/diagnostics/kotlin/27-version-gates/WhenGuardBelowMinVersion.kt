//! language-version: 2.1
fun guarded(x: Any) = when (x) {
    is String if x.length > 0 -> 1 //~ K27005 when-guard-without-opt-in
    else -> 0
}
