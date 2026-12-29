//! tests: K13003 overload-without-override
//! expect: none
open class Base {
    open fun f(x: Int) {}
}

class Derived : Base() {
    fun f() {}
}
