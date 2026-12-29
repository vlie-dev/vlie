//! tests: K04002 protected-and-companion-access
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=54a7db7ccc2f42b5
// A protected member is visible in subclasses, those written as object
// expressions included, and a class sees its companion's private members.
open class Base {
    protected fun guarded(): Int = 1
    protected val value = 1
}
class Derived : Base() {
    fun own(): Int = guarded() + value
    fun other(d: Derived): Int = d.guarded()
    inner class In { fun use(): Int = guarded() }
}
fun make(): Any = object : Base() { fun use(): Int = guarded() + value }
class C private constructor(val n: Int) {
    fun read(): Int = secret() + key
    companion object {
        private fun secret(): Int = 1
        private const val key = 2
        fun create(): C = C(1)
    }
}
