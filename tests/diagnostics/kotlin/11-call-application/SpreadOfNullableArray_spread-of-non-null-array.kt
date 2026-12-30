//! verdict: kotlinc 2.4.20 accept h=8ef49c9c1b82c4e1
//! tests: K11009 spread-of-non-null-array
//! expect: none
fun f(vararg n: Int) {}
fun g(xs: IntArray?) = f(*xs!!)
