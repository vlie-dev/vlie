//! verdict: kotlinc 2.4.20 reject h=221f6b610ffda333 INITIALIZER_TYPE_MISMATCH@41:19 INITIALIZER_TYPE_MISMATCH@43:19 INITIALIZER_TYPE_MISMATCH@45:19 INITIALIZER_TYPE_MISMATCH@47:16 INITIALIZER_TYPE_MISMATCH@49:19 CREATING_AN_INSTANCE_OF_ABSTRACT_CLASS@68:19
//! tests: K10003 values-are-called-through-their-invoke
// The call of a value is the call of its `invoke`: a member, an extension of
// its class, and one of an object, a companion object or a built-in class.
class V
class W<T>(val t: T)
operator fun V.invoke() = 1
operator fun V.invoke(s: String): String = s
operator fun <T> W<T>.invoke(): T = t
operator fun Int.invoke(): String = ""
object Single {
    operator fun invoke() = 1
}
class Named {
    companion object {
        operator fun invoke(i: Int) = 1
    }
}
class Built(val s: String) {
    companion object {
        operator fun invoke(i: Int): Int = 1
    }
}
object Extended
operator fun Extended.invoke(): Int = 1
class H(val v: V)
fun values(v: V, w: W<String>, h: H, n: Int) {
    val a: Int = v()
    val b: Int = Single()
    val c: Int = Named(1)
    val d: String = v("")
    val e: String = w()
    val f: Int = Extended()
    val g: Int = h.v()
    val i: String = n()
    val j: Int = Built(1)
    val k: Built = Built("")
    val l: Named = Named()
}
fun mismatches(v: V, w: W<String>) {
    val a: String = v()
                 // ^^^ K08001 initializer-type
    val b: String = Single()
                 // ^^^^^^^^ K08001 initializer-type
    val c: String = Named(1)
                 // ^^^^^^^^ K08001 initializer-type
    val d: Int = w()
              // ^^^ K08001 initializer-type
    val e: String = Extended()
                 // ^^^^^^^^^^ K08001 initializer-type
}
// A class name calls `invoke` of the companion object when no accessible
// constructor takes the arguments.
class Defaults(val a: Int = 1, val b: String = "") {
    companion object { operator fun invoke(c: Char): Int = 1 }
}
class Elements(vararg val xs: Int) {
    companion object { operator fun invoke(s: String): Int = 1 }
}
sealed class Closed { companion object { operator fun invoke(i: Int): String = "" } }
abstract class Open(val i: Int) { companion object { operator fun invoke(i: Int): Long = 1L } }
fun constructed(xs: IntArray) {
    val a: Defaults = Defaults(b = "x")
    val b: Int = Defaults('c')
    val c: Elements = Elements(1, *xs)
    val d: Int = Elements("")
    val e: String = Closed(1)
    val f: Open = Open(1)
               // ^^^^^^^ K14031
}
