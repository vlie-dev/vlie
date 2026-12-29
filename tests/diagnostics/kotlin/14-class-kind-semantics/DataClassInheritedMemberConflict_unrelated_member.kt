//! expect: none
//! tests: K14033 unrelated-member
open class Base {
    open fun greet(): String = "hi"
}
data class Derived(val x: Int) : Base()
