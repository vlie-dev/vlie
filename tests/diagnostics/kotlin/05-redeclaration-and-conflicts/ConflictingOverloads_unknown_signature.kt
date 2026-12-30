//! verdict: kotlinc 2.4.20 reject h=821d5ba5459c7e1f UNRESOLVED_REFERENCE@3:13
//! tests: K05003 unknown-signature
fun take(a: Missing) {} //~ K06001
fun take(a: Int) {}
