//! verdict: kotlinc 2.4.20 reject h=a652aa3719f872c4 ABSTRACT_SUPER_CALL@8:47
//! tests: K07005 selected-overload
abstract class Base {
    abstract fun convert(n: Int): Int
    open fun convert(s: String): String = s
}
class Derived : Base() {
    override fun convert(n: Int): Int = super.convert(n) //~ K07005
    override fun convert(s: String): String = super.convert(s)
}
