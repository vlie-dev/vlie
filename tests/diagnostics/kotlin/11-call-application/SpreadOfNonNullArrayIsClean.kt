//! expect: none
fun f(vararg n: Int) {}
fun g(xs: IntArray?) = f(*xs!!)
