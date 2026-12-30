//! verdict: kotlinc 2.4.20 accept h=b725b5e48c6579d4
//! tests: K11004 known-named-argument
//! expect: none
fun f(a: Int) {}
fun g() = f(a = 1)
