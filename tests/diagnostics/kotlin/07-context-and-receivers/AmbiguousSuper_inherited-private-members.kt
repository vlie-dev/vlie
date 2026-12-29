//! tests: K07003 inherited-private-members
//! verdict: kotlinc 2.4.20 reject h=461f5e68816bb1b7 AMBIGUOUS_SUPER@14:30 AMBIGUOUS_SUPER@16:30
// A supertype's scope holds private members too, inherited ones among them.
open class Grand {
    private val v = "g"
    private fun f(): String = "g"
}
open class Base : Grand()
interface Default {
    val v: String get() = "d"
    fun f(): String = "d"
}
class Derived : Base(), Default {
    fun property(): String = super.v
//                                 ^ K07003
    fun function(): String = super.f()
//                                 ^ K07003
}
