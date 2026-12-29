//! tests: K11002 receiver-named-and-default-overload-selection
//! verdict: kotlinc 2.4.20 accept h=f583d46275baa7cd
//! expect: none
class X
class Y
class A {
    fun n(a: X, b: Y) {}
    fun n() {}
    fun h(name: String, size: Int = 0) {}
    fun h(name: String, on: Boolean) {}
}
fun g(a: A, x: X, y: Y) {
    a.n(b = y, a = x)
    a.h("a")
    a.h(size = 1, name = "a")
}
