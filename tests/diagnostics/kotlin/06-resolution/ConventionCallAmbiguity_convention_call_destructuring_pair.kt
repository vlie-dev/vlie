//! verdict: kotlinc 2.4.20 accept h=9e31ada46d3a0332
//! tests: K06015 convention-call-destructuring-pair
//! expect: none
fun useEntry(p: Pair<Int, String>): Int {
    val (a, b) = p
    return a
}
