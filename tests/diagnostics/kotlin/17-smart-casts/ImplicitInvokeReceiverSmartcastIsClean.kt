//! expect: none
fun f(g: (() -> Int)?): Int {
    if (g != null) {
        return g()
    }
    return 0
}
