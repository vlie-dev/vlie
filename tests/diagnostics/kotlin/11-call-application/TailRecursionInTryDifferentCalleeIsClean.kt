//! expect: none
fun h(n: Int): Int = n

tailrec fun f(n: Int): Int {
    try { return h(n - 1) } finally {}
}
