//! expect: none
class C {
    fun v(vararg xs: Int) {}
    fun f() { v(1, 2, 3) }
}
