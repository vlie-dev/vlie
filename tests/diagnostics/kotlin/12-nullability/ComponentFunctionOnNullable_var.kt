//! verdict: kotlinc 2.4.20 reject h=ce2c667a20d4fc79 COMPONENT_FUNCTION_ON_NULLABLE@5:18 COMPONENT_FUNCTION_ON_NULLABLE@5:18
//! tests: K12010 var
fun f(p: Pair?) {
    var q: Pair? = p
    val (a, b) = q
              // ^ K12010
}

class Pair(val first: Int, val second: Int) {
    operator fun component1(): Int = first
    operator fun component2(): Int = second
}
