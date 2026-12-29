//! tests: K14033 copy-other-type
//! tests: K14034 copy-other-type
//! expect: none
open class Base {
    fun copy(x: String): Base = this
}

data class Derived(val x: Int) : Base()
