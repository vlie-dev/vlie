//! expect: none
open class Base {
    open fun greet() {}
}

class Derived : Base() {
    override fun greet() {
        super.greet()
    }
}
