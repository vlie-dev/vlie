//! verdict: kotlinc 2.4.20 reject h=4320daa4d4c2f758 UNRESOLVED_REFERENCE_WRONG_RECEIVER@15:25
// An own ordinary method on a Kotlin object expression does not suppress an
// inherited member extension of the same name.
open class Base {
    fun String.render(): Int = length
}

fun use() {
    object : Base() {
        fun render(): Int = 0

        fun test(): Int {
            val a = render()
            val b = "abc".render()
            val c = 123.render() //~ K06011 object-own-method-beside-inherited-extension
            return a + b + c
        }
    }
}
