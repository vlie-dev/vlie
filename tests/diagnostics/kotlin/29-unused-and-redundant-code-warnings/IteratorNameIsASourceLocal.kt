//! tests: K29001 read-by-loop-or-nested-code
//! options: -Wextra
//! expect: none
fun sum(xs: List<Int>): Int {
    val `$iter` = 5
    var s = 0
    for (x in xs) {
        s += `$iter`
    }
    return s
}
