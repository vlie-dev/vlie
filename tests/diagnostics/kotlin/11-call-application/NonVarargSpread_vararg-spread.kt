//! verdict: kotlinc 2.4.20 accept h=698ea1659a304f70
//! tests: K11008 vararg-spread
//! expect: none
fun f(vararg n: Int) {}
fun g(xs: IntArray) = f(*xs)
