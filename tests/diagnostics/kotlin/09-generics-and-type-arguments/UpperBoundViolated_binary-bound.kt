//! verdict: kotlinc 2.4.20 reject h=016c0fd2e0b31b9a UPPER_BOUND_VIOLATED@3:25
//! tests: K09006 binary-bound
fun f(x: java.lang.Enum<String>?) {} //~ K09006
