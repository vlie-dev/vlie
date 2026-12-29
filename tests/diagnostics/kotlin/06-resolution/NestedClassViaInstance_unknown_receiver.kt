//! verdict: kotlinc 2.4.20 reject h=7586eb1ca8e030ad UNRESOLVED_REFERENCE@4:17
//! tests: K06006 unknown-receiver
fun call() {
    val value = missing() //~ K06004
    value.Nested()
}
