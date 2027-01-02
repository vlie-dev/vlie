//! verdict: kotlinc 2.5.0 reject h=6207f24bd070a157 DATA_CLASS_OVERRIDE_CONFLICT@5:1 DATA_CLASS_OVERRIDE_DEFAULT_VALUES@5:1
open class Base {
    fun copy(x: Int): Base = this
}
data class Derived(val x: Int) : Base()
        // ^^^^^^^ K14033 final-copy
        // ^^^^^^^ K14034 final-copy
