//! verdict: kotlinc 2.4.20 accept h=c98be4516d93f347
//! tests: K06015 convention-call-for-loop-over-list
//! expect: none
fun sumOf(xs: List<Int>): Int {
    var total = 0
    for (x in xs) {
        total += x
    }
    return total
}
