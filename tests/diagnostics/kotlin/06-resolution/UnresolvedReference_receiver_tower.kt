//! tests: K06004 receiver-tower
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=4de64057a8fb64ae
// Inside a member extension the extension receiver precedes the class, and an
// inapplicable member of one receiver leaves the call to the next.
class A { fun only(x: Int) = x; fun shared() = 1; val pa = 1; fun over(x: Int) = 1 }
class B { fun shared() = "b"; val pb = "b"; fun over(x: String) = "s"
    fun A.ext() {
        val a: Int = shared()
        val b: String = pb
        val c: Int = pa
        val d: String = this@B.shared()
        val e: String = over("x")
        val f: Int = over(1)
    }
    fun lam() {
        with(A()) {
            val a: Int = shared()
            val b: String = pb
            val e: String = over("x")
        }
    }
}
open class Base { fun inherited() = 1; val ip = 2 }
class Derived : Base()
fun Derived.x(): Int = inherited() + ip
fun <T : Base> T.y(): Int = inherited() + ip
fun List<String>.z(): Int = size + first().length + get(0).length
fun Int.w(): Int = plus(1) + toLong().toInt() + this.minus(2)
fun String.v(): Int = length + substring(1).length
fun String?.u(): Int = if (this == null) 0 else length
fun <T : CharSequence> T.cs(): Int = length
fun <T> T.any(): String = toString() + hashCode()
