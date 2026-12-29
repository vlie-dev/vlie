//! tests: K14033 component-with-parameter
//! expect: none
open class Base {
    open fun component1(x: Int): Int = x
}
data class Derived(val x: Int) : Base()
