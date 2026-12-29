//! tests: K29001 source-iterator-name
//! tests: K29001 read-by-loop-or-nested-code
//! options: -Wextra
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=64091025da2620eb
fun sum(xs: List<Int>): Int {
    val `$iter` = 5
    var s = 0
    for (x in xs) {
        s += `$iter`
    }
    return s
}
