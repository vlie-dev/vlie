//! tests: K14033 copy-other-count
//! expect: none
open class Base {
    open fun copy(): Base = this
}
data class Derived(val x: Int) : Base()
