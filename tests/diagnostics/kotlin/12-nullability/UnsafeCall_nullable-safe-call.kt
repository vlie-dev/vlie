//! verdict: kotlinc 2.5.0 accept h=91962e514ca246c1
//! tests: K12004 nullable-safe-call
//! expect: none
fun f(s: String?) = s?.length
