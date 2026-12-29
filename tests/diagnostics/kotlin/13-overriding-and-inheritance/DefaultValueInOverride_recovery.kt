//! tests: K13011 recovery
open class Base {
    open fun f(x: Int, y: Int) {}
    open fun g(): Int = 0
}

class Derived : Base() {
    override fun f(x: Int = 1, y: Int) {} //~ K13011 recovery
    override fun g(): String = "" //~ K13007
}
