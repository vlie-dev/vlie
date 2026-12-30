//! verdict: kotlinc 2.4.20 reject h=a430cfdca0ae5972 COMPONENT_FUNCTION_ON_NULLABLE@4:18 COMPONENT_FUNCTION_ON_NULLABLE@4:18 INITIALIZER_TYPE_MISMATCH@14:20
//! tests: K12010 recovery
fun f(p: Pair?) {
    val (a, b) = p
              // ^ K12010
}

class Pair(val first: Int, val second: Int) {
    operator fun component1(): Int = first
    operator fun component2(): Int = second
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
