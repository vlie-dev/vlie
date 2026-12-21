//! expect: none
fun f(x: Any?): Int {
    if (x is String && x.length > 0) {
        return x.length
    }
    return 0
}
