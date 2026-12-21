class C {
    tailrec fun f(n: Int): Int {
        try { return f(n - 1) } finally {}
                  // ^^^^^^^^ K11010
    }
}
