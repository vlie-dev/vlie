//! language-version: 1.4
//! expect: none
annotation class N(val v: IntArray)
fun add(a: Int, b: Int,) = a + b
fun <T,> keep(x: T) = x
class Box<A,>(val a: A)
class Pack(val a: Int,)
val sum = add(1, 2,)
val lam = { x: Int, -> x }
val (p, q,) = Pair(1, 2)
val items = listOf(1, 2)
val first = items[0,]
val word = when (first) { 1, 2, -> "low" else -> "high" }
@N([1, 2,]) class K
