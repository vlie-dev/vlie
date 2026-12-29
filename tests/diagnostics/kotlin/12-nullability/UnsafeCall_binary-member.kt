//! verdict: kotlinc 2.4.20 reject h=c61981b554110e8b UNSAFE_CALL@3:34
//! tests: K12004 binary-member
fun f(x: java.time.Duration?) = x.toMillis() //~ K12004
