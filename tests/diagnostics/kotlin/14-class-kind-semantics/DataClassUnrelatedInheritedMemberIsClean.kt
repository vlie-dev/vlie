//! expect: none
open class Base {
    open fun greet(): String = "hi"
}
data class Derived(val x: Int) : Base()
