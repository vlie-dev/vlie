//! verdict: kotlinc 2.4.20 reject h=f0b6c96abd7af45c NO_VALUE_FOR_PARAMETER@4:11 NAMED_PARAMETER_NOT_FOUND@4:13
//! tests: K11004 unknown-function-parameter
fun f(a: Int) {}
fun g() = f(b = 1)
             // ^ K11004
