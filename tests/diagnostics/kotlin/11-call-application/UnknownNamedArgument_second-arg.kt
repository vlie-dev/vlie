//! verdict: kotlinc 2.4.20 reject h=5eea267a85e3c05a NO_VALUE_FOR_PARAMETER@4:11 NAMED_PARAMETER_NOT_FOUND@4:16
//! tests: K11004 second-arg
fun f(a: Int, b: Int) {}
fun g() = f(1, c = 2)
                // ^ K11004
