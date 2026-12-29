//! verdict: kotlinc 2.4.20 accept h=6bbec1c091bf70b8
//! tests: K12010 component-function-on-non-null-value
//! expect: none
fun f(p: Pair) {
    val (a, b) = p
}

class Pair(val first: Int, val second: Int) {
    operator fun component1(): Int = first
    operator fun component2(): Int = second
}
