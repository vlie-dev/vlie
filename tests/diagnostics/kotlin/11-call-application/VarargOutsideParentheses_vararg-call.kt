//! verdict: kotlinc 2.4.20 accept h=37deefdaf5d4d20e
//! tests: K11011 vararg-call
//! expect: none
class C {
    fun v(vararg xs: Int) {}
    fun f() { v(1, 2, 3) }
}
