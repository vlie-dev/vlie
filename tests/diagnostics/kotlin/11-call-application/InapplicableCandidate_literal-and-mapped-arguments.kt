//! tests: K11003 literal-and-mapped-arguments
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a46cbdb934d88e85
fun <T : Any> T.index(other: T): Int = 0
fun use(): Int {
    val total: Double = listOf(1.0).sum()
    val counted = generateSequence(1) { it + 1 }.take(3).sum()
    return counted + total.toInt() + 1.index(2) + listOf(1, 2).sum()
}
