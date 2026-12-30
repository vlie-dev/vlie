//! tests: K07002 anonymous-object-header
//! tests: K07003 anonymous-object-body
open class Box(val n: Int)
val top: Box = object : Box(super.hashCode()) {} //~ K07002
interface First { fun value(): Int = 1 }
interface Second { fun value(): Int = 2 }
fun make(): First = object : First, Second {
    override fun value(): Int = super.value() //~ K07003
}
open class DefaultBase { fun withDefault(n: Int = 0): Int = n }
fun makeDefault(): DefaultBase = object : DefaultBase() {
    fun call(): Int = super.withDefault() //~ K13012
}
