// The branches of one expression decide each other's open type arguments,
// whichever comes first and whichever class builds them.
open class Both<A, B>(val a: A, val b: B)

class Sub<A, B>(a: A, b: B) : Both<A, B>(a, b)

fun joins(n: Int) {
    val first = when (n) {
        0 -> Pair(emptyList(), listOf("x"))
        1 -> Pair(listOf(1), emptyList())
        else -> Pair(listOf(2), listOf("y"))
    }
    val last = when (n) {
        0 -> Pair(listOf(1), emptyList())
        1 -> Pair(emptyList(), listOf("x"))
        else -> Pair(listOf(2), listOf("y"))
    }
    val inherited = when (n) {
        0 -> Both(emptyList(), listOf("x"))
        1 -> Sub(listOf(1), emptyList())
        else -> Both(listOf(2), listOf("y"))
    }
    val nullable = when (n) {
        0 -> Pair(emptyList(), listOf<String?>("x"))
        1 -> Pair(listOf(1), emptyList())
        else -> Pair(listOf(2), listOf("y"))
    }
    val invariant = when (n) {
        0 -> Pair(mutableListOf(), mutableListOf("x"))
        1 -> Pair(mutableListOf(1), mutableListOf())
        else -> Pair(mutableListOf(2), mutableListOf("y"))
    }
    val nested = when (n) {
        0 -> listOf(Pair(emptyList(), "x"))
        1 -> listOf(Pair(listOf(1), "z"))
        else -> emptyList()
    }
    val chained =
        if (n == 0) {
            Pair(emptyList(), listOf("x"))
        } else if (n == 1) {
            Pair(listOf(1), emptyList())
        } else {
            Pair(listOf(2), listOf("y"))
        }
    val caught =
        try {
            Pair(emptyList(), listOf("x"))
        } catch (e: IllegalStateException) {
            Pair(listOf(1), emptyList())
        } catch (e: Exception) {
            Pair(listOf(2), listOf("y"))
        }
}
