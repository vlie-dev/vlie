//! tests: K14033 copy-other-return-type
//! tests: K14033 copy-wider-return-type
//! tests: K14034 copy-other-return-type
//! verdict: kotlinc 2.5.0 reject h=7bd511d58d306a1a DATA_CLASS_OVERRIDE_CONFLICT@13:1 DATA_CLASS_OVERRIDE_DEFAULT_VALUES@13:1 DATA_CLASS_OVERRIDE_DEFAULT_VALUES@17:1
open class Base {
    open fun copy(x: Int): String = ""
}

interface Wide {
    fun copy(x: Int): Any
}

data class Derived(val x: Int) : Base()
        // ^^^^^^^ K14033 copy-other-return-type
        // ^^^^^^^ K14034 copy-other-return-type

data class Fitting(val x: Int) : Wide
        // ^^^^^^^ K14034
