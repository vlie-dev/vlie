//! tests: K06008 implicit-receiver-extension-order
//! verdict: kotlinc 2.5.0 reject h=26b81f3043449cba INITIALIZER_TYPE_MISMATCH@19:22 INITIALIZER_TYPE_MISMATCH@20:22 INITIALIZER_TYPE_MISMATCH@21:22 INITIALIZER_TYPE_MISMATCH@22:22 INITIALIZER_TYPE_MISMATCH@27:26 INITIALIZER_TYPE_MISMATCH@28:26 INITIALIZER_TYPE_MISMATCH@37:22
// An implicit receiver is asked for its members and then for every extension
// it fits, before the next receiver out and before a plain top-level
// declaration. A local declaration comes before both.
val String.top: String get() = this
fun String.call(): String = this
val top: Int = 1
fun call(): Int = 1

class Outer {
    val String.member: String get() = this
    val member: Int = 2
    fun String.own(): String = this
    fun own(): Int = 2
    val top: Int = 3

    fun String.inExtension() {
        val a: Int = top //~ K08001
        val b: Int = call() //~ K08001
        val c: Int = member //~ K08001
        val d: Int = own() //~ K08001
    }

    fun inLiteral() {
        with("s") {
            val a: Int = member //~ K08001
            val b: Int = own() //~ K08001
        }
        val a: Int = top
        val b: Int = own()
    }
}

fun local(top: Boolean) {
    with("s") {
        val a: Int = top //~ K08001
    }
}
