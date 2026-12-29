//! expect: none
//! tests: K14033 unrelated-final-member
open class Base {
    fun helper(): Int = 1
}
data class Derived(val x: Int) : Base()
