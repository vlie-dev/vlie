//! verdict: kotlinc 2.4.20 reject h=59999db6d1698f7b NO_VALUE_FOR_PARAMETER@5:15
//! tests: K11002 too-few-arguments
class C {
    fun g(x: Int) {}
    fun f() { g() }
           // ^^^ K11002
}
