//! tests: K10003 common-supertype-of-branches
//! verdict: kotlinc 2.4.20 reject h=d488aadd38bf92e1 INITIALIZER_TYPE_MISMATCH@18:17 INITIALIZER_TYPE_MISMATCH@19:17 INITIALIZER_TYPE_MISMATCH@20:29
import java.io.Serializable
interface I
interface J
class A : I, J
class B : I, J
fun use(c: Boolean, ints: List<Int>, texts: List<String>, a: A, b: B, mutable: MutableList<Int>, other: MutableList<String>) {
    val value = if (c) 1 else "a"
    val s: Serializable = value
    val k: Comparable<*> = value
    val list = if (c) ints else texts
    val any: List<Any> = list
    val serializable: List<Serializable> = list
    val both = if (c) a else b
    val i: I = both
    val j: J = both
    val x: Unit = if (c) mutable else other //~ K08001
    val y: Unit = if (c) mutable else texts //~ K08001
    val z: MutableList<Any> = if (c) mutable else other //~ K08001
}
