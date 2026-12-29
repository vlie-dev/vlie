//! verdict: kotlinc 2.4.20 reject h=1576bf065b161bb3 NON_VARARG_SPREAD@4:25 ARGUMENT_TYPE_MISMATCH@4:26
//! tests: K11008 fixed-param
fun f(a: Int, b: Int) {}
fun g(xs: IntArray) = f(*xs, 1)
                     // ^^^ K11008
