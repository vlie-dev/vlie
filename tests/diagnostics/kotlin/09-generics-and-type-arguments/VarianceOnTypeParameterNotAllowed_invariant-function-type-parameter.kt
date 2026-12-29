//! verdict: kotlinc 2.4.20 accept h=018fa0f407a1119f
//! tests: K09004 invariant-function-type-parameter
//! expect: none
fun <T> identity(x: T): T = x
