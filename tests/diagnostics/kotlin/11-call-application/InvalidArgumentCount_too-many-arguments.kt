//! verdict: kotlinc 2.4.20 reject h=7868cf2907bdcde2 TOO_MANY_ARGUMENTS@5:20 TOO_MANY_ARGUMENTS@5:23
//! tests: K11002 too-many-arguments
class C {
    fun g(x: Int) {}
    fun f() { g(1, 2, 3) }
           // ^^^^^^^^^^ K11002
}
