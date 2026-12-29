//! tests: K46001 unresolved-value
//! verdict: kotlinc 2.4.20 reject h=6fad273b1b0ac0ba UNRESOLVED_REFERENCE@3:19
fun f(): String = missing() //~ K06004
