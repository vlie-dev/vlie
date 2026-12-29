//! tests: K06009 companion-values-and-receivers
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=b76b33659e4b722e
// A class name with a companion object is that object as a value, through a
// typealias too, and the companions of a class and its superclasses are implicit
// receivers in its body. A typealias has type parameters of its own.
open class A { companion object { fun bar() = 1; val q = 2 }
    fun u(): Int = foo() + bar() + q }
open class B : A() { companion object { fun bar() = "" }
    fun w(): String = foo() + bar() }
fun A.Companion.foo() = 1
fun B.Companion.foo() = ""
class D : B() { fun z(): String = foo() + bar() }
class WC { companion object { val s = 1 } }
typealias TWC = WC
object Obj { fun x() = 1 }
typealias TO = Obj
class G<T>(val t: T) { companion object { val s = 1 } }
typealias TG<X> = G<X>
typealias One<X> = Map<X, Int>
fun al(m: One<String>): Int {
    val c = TWC
    val o = TO
    val g = TG
    return c.s + o.x() + TWC.s + TO.x() + g.s + TG.s + m.size
}
fun gen(): TG<Int> = TG(1)
fun gen2(): TG<Int> = TG<Int>(1)
