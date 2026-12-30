//! language-version: 2.0
//! kotlin-compiler: 2.0.10
//! tests: K22005 variable-subject
//! verdict: kotlinc 2.0.10 reject h=1f050099830680ab ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@5:36
fun first(value: Int): Int = when (var x = value) { //~ K22005 variable-subject
    else -> 0
}
