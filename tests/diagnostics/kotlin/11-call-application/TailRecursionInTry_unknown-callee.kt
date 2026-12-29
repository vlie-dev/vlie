//! verdict: kotlinc 2.4.20 reject h=c1cd6b6adb6f6bfc UNRESOLVED_REFERENCE@4:24
//! tests: K11010 unknown-callee
tailrec fun f(n: Int): Int = try {
    if (n == 0) 0 else missing(n - 1) //~ K06004
} finally {}
