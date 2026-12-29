//! expect: none
//! tests: K12004 null-check-after-loop
fun afterLoop(x: String?, count: Int): Int {
    var i = 0
    while (i < count) { i++ }
    if (x == null) return 0
    return x.length
}
