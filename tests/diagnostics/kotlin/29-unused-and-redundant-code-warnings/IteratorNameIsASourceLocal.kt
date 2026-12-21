//! tests: K29001 read-by-loop-or-nested-code
//! enable: K29001, K29002, K29003, K29004
//! expect: none
fun sum(xs: List<Int>): Int {
    val `$iter` = 5
    var s = 0
    for (x in xs) {
        s += `$iter`
    }
    return s
}
