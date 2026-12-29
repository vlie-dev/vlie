//! verdict: kotlinc 2.4.20 reject h=e686f78f16155136 COMPONENT_FUNCTION_ON_NULLABLE@4:18 COMPONENT_FUNCTION_ON_NULLABLE@4:18
//! tests: K12010 param
fun f(p: Pair?) {
    val (a, b) = p
              // ^ K12010
}

class Pair(val first: Int, val second: Int) {
    operator fun component1(): Int = first
    operator fun component2(): Int = second
}
