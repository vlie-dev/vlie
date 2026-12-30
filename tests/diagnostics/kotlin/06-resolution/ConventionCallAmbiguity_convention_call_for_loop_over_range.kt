//! verdict: kotlinc 2.5.0 accept h=fc3ad424c602a770
//! tests: K06015 convention-call-for-loop-over-range
//! expect: none
fun sumRange(): Int {
    var total = 0
    for (i in 1..10) {
        total += i
    }
    return total
}
