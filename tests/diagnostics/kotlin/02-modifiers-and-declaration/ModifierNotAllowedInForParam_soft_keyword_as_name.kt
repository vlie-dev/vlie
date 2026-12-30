//! verdict: kotlinc 2.4.20 accept h=7a912e1d3e1f6e77
//! tests: K02006 soft-keyword-as-name
//! expect: none
fun f(xs: List<Int>): Int {
    var sum = 0
    for (open in xs) {
        sum += open
    }
    return sum
}
