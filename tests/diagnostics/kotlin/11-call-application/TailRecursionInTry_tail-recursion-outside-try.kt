//! verdict: kotlinc 2.4.20 accept h=089b15246e33f106
//! tests: K11010 tail-recursion-outside-try
//! expect: none
tailrec fun f(n: Int): Int {
    if (n <= 0) return n
    return f(n - 1)
}
