//! tests: K14033 component-other-type
//! tests: K14033 component-wider-type
//! verdict: kotlinc 2.5.0 reject h=38f751ea7013b0f7 DATA_CLASS_OVERRIDE_CONFLICT@12:1
open class Base {
    open operator fun component1(): String = ""
}

interface Wide {
    operator fun component1(): Number
}

data class Derived(val x: Int) : Base()
        // ^^^^^^^ K14033 component-other-type

// An `Int` is a `Number`.
data class Fitting(val x: Int) : Wide
