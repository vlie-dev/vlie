//! verdict: kotlinc 2.4.20 accept h=5480c9d7c1de6ccc NO_TAIL_CALLS_FOUND@4:5 TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED@5:22
//! tests: K11010 member-function
class C {
    tailrec fun f(n: Int): Int {
        try { return f(n - 1) } finally {}
                  // ^^^^^^^^ K11010
    }
}
