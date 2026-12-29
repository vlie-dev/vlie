//! verdict: kotlinc 2.4.20 accept h=8ada72912f24e7b2
//! tests: K11002 default-param-omitted
//! expect: none
class C {
    fun g(x: Int = 0) {}
    fun f() { g() }
}
