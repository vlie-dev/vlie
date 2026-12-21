//! expect: none
open class Base {
    fun helper(): Int = 1
}
data class Derived(val x: Int) : Base()
