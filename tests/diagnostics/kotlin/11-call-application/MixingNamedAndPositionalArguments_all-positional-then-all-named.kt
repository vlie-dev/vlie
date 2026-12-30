//! verdict: kotlinc 2.4.20 accept h=5f7ba5a11e524f37
//! tests: K11007 all-positional-then-all-named
//! expect: none
fun f(a: Int, b: Int, c: Int) {}
fun g() = f(1, b = 2, c = 3)
