//! verdict: kotlinc 2.4.20 reject h=05e564dd791cd25f UNRESOLVED_REFERENCE@6:16
//! tests: K10003 unknown-argument
//! tests: K10004 unknown-argument
//! tests: K10005 unknown-argument
fun <T : Number> pick(a: T, b: T): T = a
fun f() = pick(missing, 1) //~ K06004
