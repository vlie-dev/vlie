//! verdict: kotlinc 2.4.20 accept h=7ee9e6ddf791dc6d
//! tests: K11005 named-argument-no-duplicate
//! expect: none
fun f(a: Int, b: Int) {}
fun g() = f(a = 1, b = 2)
