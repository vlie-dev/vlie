//! tests: K06007 uncallable-local-hides-no-function
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=85304dab03ba1c17
// A local whose value can't be called hides no function of its name.
fun only(s: String): String = s
class Box(val size: Int) { fun total(scale: Int): Int = size * scale }

fun number(): String { val only = 1; return only("x") }
fun declared(): String { val only: Int = 1; return only("x") }
fun text(): String { val only = "a"; return only(only) }
fun nested(): Int {
    fun step(by: Int): Int = by
    return run { val step = 2; step(step) }
}
fun member(): Int { val total = 3; return Box(1).total(total) }
