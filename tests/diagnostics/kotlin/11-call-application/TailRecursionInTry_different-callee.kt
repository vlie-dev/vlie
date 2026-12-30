//! verdict: kotlinc 2.4.20 accept h=d85d4f7d26b274b8 NO_TAIL_CALLS_FOUND@6:1
//! tests: K11010 different-callee
//! expect: none
fun h(n: Int): Int = n

tailrec fun f(n: Int): Int {
    try { return h(n - 1) } finally {}
}
