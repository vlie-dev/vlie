//! tests: K14033 own-overload
//! tests: K14034 own-overload
//! verdict: kotlinc 2.5.0 reject h=d8ae16bab86fdf59 DATA_CLASS_OVERRIDE_CONFLICT@9:1 DATA_CLASS_OVERRIDE_DEFAULT_VALUES@9:1
open class Base {
    fun component1(): Int = 0
    open fun copy(x: Int): Base = this
}

data class Derived(val x: Int) : Base() {
        // ^^^^^^^ K14033 own-overload
        // ^^^^^^^ K14034 own-overload
    fun component1(extra: Int) = extra
    fun copy() = this
}
