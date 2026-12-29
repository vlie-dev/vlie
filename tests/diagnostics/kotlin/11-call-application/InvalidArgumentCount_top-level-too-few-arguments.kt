//! verdict: kotlinc 2.4.20 reject h=0c20cc0b1f557491 NO_VALUE_FOR_PARAMETER@5:11
//! tests: K11002 top-level-too-few-arguments
fun g(x: Int) {}

fun f() { g() }
       // ^^^ K11002
