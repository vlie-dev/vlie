//! expect: none
//! tests: K22007 comma-with-subject
fun f(v: Int) = when (v) {
    1, 2 -> "low"
    else -> "other"
}
