//! expect: none
class C {
    fun h(b: () -> Unit) {}
    fun f() { h { } }
}
