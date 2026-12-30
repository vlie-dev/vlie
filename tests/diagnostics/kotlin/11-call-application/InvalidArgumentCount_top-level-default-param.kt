//! verdict: kotlinc 2.4.20 accept h=31eb1459a70836b5
//! tests: K11002 top-level-default-param
//! expect: none
fun g(x: Int = 0) {}

fun f() { g() }
