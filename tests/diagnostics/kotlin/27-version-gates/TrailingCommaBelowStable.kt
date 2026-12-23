//! language-version: 1.3
annotation class N(val v: IntArray)
fun add(a: Int, b: Int,) = a + b //~ K27010 trailing-comma-below-1-4
fun <T,> keep(x: T) = x //~ K27010 trailing-comma-below-1-4
class Box<A,>(val a: A) //~ K27010 trailing-comma-below-1-4
class Pack(val a: Int,) //~ K27010 trailing-comma-below-1-4
val sum = add(1, 2,) //~ K27010 trailing-comma-below-1-4
val lam = { x: Int, -> x } //~ K27010 trailing-comma-below-1-4
val (p, q,) = Pair(1, 2) //~ K27010 trailing-comma-below-1-4
val items = listOf(1, 2)
val first = items[0,] //~ K27010 trailing-comma-below-1-4
val word = when (first) { 1, 2, -> "low" else -> "high" } //~ K27010 trailing-comma-below-1-4
@N([1, 2,]) class K //~ K27010 trailing-comma-below-1-4
