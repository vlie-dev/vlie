//! verdict: kotlinc 2.4.20 reject h=7e9c37e90b5676ef NO_VALUE_FOR_PARAMETER@4:11 ARGUMENT_PASSED_TWICE@4:16
//! tests: K11005 positional-then-named
fun f(a: Int, b: Int) {}
fun g() = f(1, a = 2)
                // ^ K11005
