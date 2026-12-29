//! tests: K13007 delegated-member
//! verdict: kotlinc 2.4.20 reject h=8629842032a8233a RETURN_TYPE_MISMATCH_ON_OVERRIDE@27:27
open class Base {
    open fun label(): Any = ""

    open val size: Any = 0
}

interface Named {
    fun label(): String

    val size: Int
}

open class Delegating(named: Named) : Base(), Named by named

fun read(value: Delegating): Int = value.label().length + value.size

class Agreeing(named: Named) : Delegating(named) {
    override fun label(): String = super.label()

    override val size: Int
        get() = super.size
}

class Widening(named: Named) : Delegating(named) {
    override fun label(): Any = ""
    //           ^^^^^ K13007 delegated-member
}
