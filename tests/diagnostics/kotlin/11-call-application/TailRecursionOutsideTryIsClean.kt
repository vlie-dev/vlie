//! expect: none
tailrec fun f(n: Int): Int {
    if (n <= 0) return n
    return f(n - 1)
}
