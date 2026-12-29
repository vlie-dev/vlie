//! verdict: kotlinc 2.4.20 accept h=cdd661e1da7ba345 NO_TAIL_CALLS_FOUND@5:1
//! tests: K11010 suppressed
//! expect: none
@Suppress("TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED")
tailrec fun f(n: Int): Int = try {
    if (n == 0) 0 else f(n - 1)
} finally {}
