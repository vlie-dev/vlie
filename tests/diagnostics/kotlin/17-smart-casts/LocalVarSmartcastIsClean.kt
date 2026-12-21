//! expect: none
fun f(p: String?): Int {
    var x = p
    if (x != null) {
        return x.length
    }
    return 0
}
