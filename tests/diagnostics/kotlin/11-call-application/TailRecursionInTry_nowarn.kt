//! verdict: kotlinc 2.4.20 accept h=873c7e0a889cd66f
//! tests: K11010 nowarn
//! options: -nowarn
//! expect: none
tailrec fun f(n: Int): Int = try {
    if (n == 0) 0 else f(n - 1)
} finally {}
