fun f(p: Pair?) {
    val (a, b) = p
              // ^ K12010
}

class Pair(val first: Int, val second: Int) {
    operator fun component1(): Int = first
    operator fun component2(): Int = second
}
