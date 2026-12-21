fun f(t: Triple?) {
    val (x, y, z) = t
                 // ^ K12010
}

class Triple(val a: Int, val b: Int, val c: Int) {
    operator fun component1(): Int = a
    operator fun component2(): Int = b
    operator fun component3(): Int = c
}
