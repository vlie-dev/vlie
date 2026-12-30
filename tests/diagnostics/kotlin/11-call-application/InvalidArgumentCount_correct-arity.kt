//! verdict: kotlinc 2.4.20 accept h=5f3235936738604d
//! tests: K11002 correct-arity
//! expect: none
class C {
    fun g(x: Int, y: Int) {}
    fun f() { g(1, 2) }
}
