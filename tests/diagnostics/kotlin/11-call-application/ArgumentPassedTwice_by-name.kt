//! verdict: kotlinc 2.4.20 reject h=4946bfbdb943a551 NO_VALUE_FOR_PARAMETER@4:11 ARGUMENT_PASSED_TWICE@4:20
//! tests: K11005 by-name
fun f(a: Int, b: Int) {}
fun g() = f(a = 1, a = 2)
                    // ^ K11005
