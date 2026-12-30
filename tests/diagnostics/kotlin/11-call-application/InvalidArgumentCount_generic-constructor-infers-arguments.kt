//! tests: K11002 generic-constructor-infers-arguments
//! verdict: kotlinc 2.4.20 reject h=ec4f01766bfb01c0 INITIALIZER_TYPE_MISMATCH@16:19 INITIALIZER_TYPE_MISMATCH@17:19 INITIALIZER_TYPE_MISMATCH@18:19 INITIALIZER_TYPE_MISMATCH@19:19 INITIALIZER_TYPE_MISMATCH@20:19 INITIALIZER_TYPE_MISMATCH@21:17 INITIALIZER_TYPE_MISMATCH@22:17
import java.util.Collections
class Box<T>(val value: T)
fun <A> box(a: A): Box<A> = Box(a)
fun nullable(): String? = null
fun arrays(): Int = Array(3) { IntArray(3) }.sumOf { it.sum() }
fun rows(grid: Array<IntArray>) = grid.sumOf { it.sum() }
fun use(ints: Collection<Int>, mutable: MutableList<Int>) {
    val length: Int = Array(3) { "a" }[0].length
    val row: IntArray = Array(3) { IntArray(3) }.first()
    val long: Long = Box(1).value.toLong()
    val copied: ArrayList<Int> = ArrayList(mutable)
    val widened: ArrayList<Any> = ArrayList(ints)
    val largest: Int = Collections.max(mutable) //~ K46001
    val a: String = Box(1) //~ K08001
    val b: String = Box(nullable()) //~ K08001
    val c: String = Array(3) { IntArray(3) } //~ K08001
    val d: String = box(1) //~ K08001
    val e: String = Box<Int>(1) //~ K08001
    val f: Unit = ArrayList(ints) //~ K08001
    val g: Unit = Pair(1, nullable()) //~ K08001
}
