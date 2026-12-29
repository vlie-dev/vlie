//! verdict: kotlinc 2.4.20 reject h=a77d7bb5e803efc0 ARGUMENT_TYPE_MISMATCH@4:13
//! tests: K11003 argument-type-mismatch
fun f(n: Int) {}
fun g() = f("text")
       // ^^^^^^^^^ K11003
