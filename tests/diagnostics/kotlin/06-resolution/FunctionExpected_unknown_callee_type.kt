//! verdict: kotlinc 2.4.20 reject h=c56c6f09108a7c66 UNRESOLVED_REFERENCE@4:17 UNRESOLVED_REFERENCE@5:5
//! tests: K06007 unknown-callee-type
fun call() {
    val value = missing() //~ K06004
    value()
}
