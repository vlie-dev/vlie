//! expect: none
//! tests: K01010 optional-clauses-absent
//! verdict: kotlinc 2.4.20 accept h=4c739959fe53dc72
var a: Int = 1
    set(value) { field = value }
val f: (Int) -> Unit = { x -> }
fun g(b: List<Int>, p: Pair<Int, Int>) {
    for (x in b) {}
    val (c, d) = p
    when (val e = b) { else -> {} }
    val h = fun() = 1
}
