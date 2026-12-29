//! tests: K11007 mixing-named-and-positional-three-args
//! verdict: kotlinc 2.4.20 reject h=ade6db3f1bd39cb8 NO_VALUE_FOR_PARAMETER@4:11 MIXING_NAMED_AND_POSITIONAL_ARGUMENTS@4:27
fun f(a: Int, b: Int, c: Int) {}
fun g() = f(b = 1, a = 2, 3)
                       // ^ K11007
