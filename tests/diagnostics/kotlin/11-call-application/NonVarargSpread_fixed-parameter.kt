//! verdict: kotlinc 2.4.20 reject h=89a3d74057864a39 NON_VARARG_SPREAD@4:25 ARGUMENT_TYPE_MISMATCH@4:26
//! tests: K11008 fixed-parameter
fun f(n: Int) {}
fun g(xs: IntArray) = f(*xs)
                     // ^^^ K11008
