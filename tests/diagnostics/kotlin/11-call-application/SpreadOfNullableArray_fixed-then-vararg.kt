//! verdict: kotlinc 2.4.20 reject h=027cb8f44c495b29 SPREAD_OF_NULLABLE@4:29 ARGUMENT_TYPE_MISMATCH@4:30
//! tests: K11009 fixed-then-vararg
fun f(a: Int, vararg n: Int) {}
fun g(xs: IntArray?) = f(1, *xs)
                          // ^^ K11009
