//! verdict: kotlinc 2.4.20 reject h=1a2d31234dc877dc SPREAD_OF_NULLABLE@4:26 ARGUMENT_TYPE_MISMATCH@4:27
//! tests: K11009 nullable-array
fun f(vararg n: Int) {}
fun g(xs: IntArray?) = f(*xs)
                       // ^^ K11009
