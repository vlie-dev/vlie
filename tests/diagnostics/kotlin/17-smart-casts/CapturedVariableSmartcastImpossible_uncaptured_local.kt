//! expect: none
//! tests: K17005 uncaptured-local
fun f(p: String?): Int {
    var x = p
    if (x != null) {
        return x.length
    }
    return 0
}
