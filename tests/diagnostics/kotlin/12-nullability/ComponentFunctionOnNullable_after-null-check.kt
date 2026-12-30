//! verdict: kotlinc 2.5.0 accept h=674094cfc6c1b2cc
//! tests: K12010 after-null-check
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
