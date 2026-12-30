//! verdict: kotlinc 2.5.0 accept h=54148561e46864fe
//! tests: K10001 non-recursive-implicit-call
//! expect: none
fun g(): Int = 1
fun f() = g()
