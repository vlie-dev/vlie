//! expect: none
fun f(p: Pair?) {
    if (p != null) {
        val (a, b) = p
    }
}

class Pair(val first: Int, val second: Int) {
    operator fun component1(): Int = first
    operator fun component2(): Int = second
}
