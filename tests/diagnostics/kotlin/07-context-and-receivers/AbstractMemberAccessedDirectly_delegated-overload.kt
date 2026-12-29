//! verdict: kotlinc 2.4.20 reject h=586100b926b41774 ABSTRACT_SUPER_CALL@8:53
//! tests: K07005 delegated-overload
interface Contract { fun convert(n: Int): Int }
abstract class Base(delegate: Contract) : Contract by delegate {
    abstract fun convert(s: String): String
}
abstract class Derived(delegate: Contract) : Base(delegate) {
    override fun convert(s: String): String = super.convert(s) //~ K07005
    fun use(): Int = super.convert(1)
}
