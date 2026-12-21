//! expect: none
fun add(a: Int?, b: Int): Int {
    if (a != null) {
        return a + b
    }
    return b
}
