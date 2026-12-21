tailrec fun f(n: Int): Unit {
    try {
        f(n - 1)
     // ^^^^^^^^ K11010
    } finally {
    }
}
