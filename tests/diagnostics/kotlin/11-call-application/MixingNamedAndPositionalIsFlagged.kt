//! verdict: kotlinc 2.4.20 reject h=ebee326a6cfdcfd3 NO_VALUE_FOR_PARAMETER@3:11 MIXING_NAMED_AND_POSITIONAL_ARGUMENTS@3:20
fun f(a: Int, b: Int) {}
fun g() = f(b = 1, 2)
                // ^ K11007
