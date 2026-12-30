//! expect: none
interface First { fun value(): Int = 1 }
interface Second { fun value(): Int = 2 }
open class Base(val n: Int = 0) { open fun value(): Int = 3 }
class Outer : Base() {
    fun make(): Base = object : Base(super.value()), First, Second {
        override fun value(): Int = super@Outer.value()
    }
}
