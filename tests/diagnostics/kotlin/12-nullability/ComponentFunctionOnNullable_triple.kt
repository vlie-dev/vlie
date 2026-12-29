//! verdict: kotlinc 2.4.20 reject h=574fa8539d520252 COMPONENT_FUNCTION_ON_NULLABLE@4:21 COMPONENT_FUNCTION_ON_NULLABLE@4:21 COMPONENT_FUNCTION_ON_NULLABLE@4:21
//! tests: K12010 triple
fun f(t: Triple?) {
    val (x, y, z) = t
                 // ^ K12010
}

class Triple(val a: Int, val b: Int, val c: Int) {
    operator fun component1(): Int = a
    operator fun component2(): Int = b
    operator fun component3(): Int = c
}
