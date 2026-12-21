//! expect: none
fun run(g: (() -> Int)?): Int {
    if (g != null) {
        return g()
    }
    return 0
}
