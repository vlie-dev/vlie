//! verdict: kotlinc 2.4.20 accept h=ad1a4bfc23021668 NO_TAIL_CALLS_FOUND@3:1 TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED@5:9
//! tests: K11010 no-return
tailrec fun f(n: Int): Unit {
    try {
        f(n - 1)
     // ^^^^^^^^ K11010
    } finally {
    }
}
