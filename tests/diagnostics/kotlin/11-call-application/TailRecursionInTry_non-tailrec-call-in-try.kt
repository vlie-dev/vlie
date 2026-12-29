//! verdict: kotlinc 2.4.20 accept h=c6b5bee41128647c
//! tests: K11010 non-tailrec-call-in-try
//! expect: none
fun f(n: Int): Int {
    try { return f(n - 1) } finally {}
}
