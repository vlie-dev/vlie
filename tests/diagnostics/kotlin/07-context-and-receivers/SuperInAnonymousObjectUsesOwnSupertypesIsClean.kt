//! expect: none
interface First { fun value(): Int = 1 }
interface Second { fun value(): Int = 2 }
open class Base { open fun value(): Int = 3 }
class Outer : First, Second {
    override fun value(): Int = 4
    fun make() = object : Base() {
        override fun value(): Int = super.value()
    }
}

open class DefaultBase { fun value(n: Int = 0): Int = n }
class OtherOuter : DefaultBase() {
    fun make() = object : Base() {
        override fun value(): Int = super.value()
    }
}
