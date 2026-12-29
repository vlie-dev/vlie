//! verdict: kotlinc 2.4.20 accept h=1513c3a60a5e4a8a NO_TAIL_CALLS_FOUND@3:1 TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED@4:18
//! tests: K11010 recursive-try-return
tailrec fun f(n: Int): Int {
    try { return f(n - 1) } finally {}
              // ^^^^^^^^ K11010
}
