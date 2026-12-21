//! expect: none
open class Base {
    open fun hook() {}
    open val tag: String = "b"
}

class Derived : Base() {
    override fun hook() {}
    override val tag: String = "d"
}
