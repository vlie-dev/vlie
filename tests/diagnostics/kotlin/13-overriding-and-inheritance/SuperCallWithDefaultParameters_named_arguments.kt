//! tests: K13012 named-arguments
//! expect: none
open class A {
    open fun f(x: Int, y: Int = 5) {}
}

class B : A() {
    override fun f(x: Int, y: Int) {
        super.f(x = 1, y = 2)
    }
}
