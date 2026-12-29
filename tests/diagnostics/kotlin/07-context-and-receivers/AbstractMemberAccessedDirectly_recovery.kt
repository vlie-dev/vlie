//! verdict: kotlinc 2.4.20 reject h=ec03d9561be8ab3f ABSTRACT_SUPER_CALL@8:28
//! tests: K07005 recovery
abstract class Base {
    abstract fun number(): Int
}
class Derived : Base() {
    override fun number(): Int {
        val n: Int = super.number() //~ K07005
        val text: String = "ok"
        return n + text.length
    }
}
