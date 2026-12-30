//! verdict: kotlinc 2.5.0 reject h=553d889407732ea0 UNRESOLVED_REFERENCE@4:11
//! tests: K10001 unknown-callee
//! tests: K10002 unknown-callee
fun f() = missing() //~ K06004
