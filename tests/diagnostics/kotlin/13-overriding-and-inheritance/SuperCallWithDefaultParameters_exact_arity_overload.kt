//! tests: K13012 exact-arity-overload
//! expect: none
open class Base {
    open fun f(x: Int) {}
    open fun f(x: Int, y: Int = 2) {}
}

class Derived : Base() {
    fun run() {
        super.f(1)
    }
}
