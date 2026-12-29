//! tests: K06008 specific-overload-beats-self-bounded-one
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=afae6406a033dcfa
// An overload for the argument's class is more specific than one for a type
// parameter bounded by `Comparable` of itself.
fun Int.pick(other: Int): Int = other
fun <T : Comparable<T>> T.pick(other: T): String = "$other"
fun choose(value: Int): Int = value
fun <T : Comparable<T>> choose(value: T): String = "$value"

fun picked(x: Int): Int = x.pick(5)
fun other(x: Long): String = x.pick(6L)
fun chosen(): Int = choose(5)
fun generic(): String = choose("a")
