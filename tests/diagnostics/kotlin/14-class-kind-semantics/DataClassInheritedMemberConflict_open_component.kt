//! expect: none
//! tests: K14033 open-component
open class Base {
    open fun component1(): Int = 0
}
data class Derived(val x: Int) : Base()
