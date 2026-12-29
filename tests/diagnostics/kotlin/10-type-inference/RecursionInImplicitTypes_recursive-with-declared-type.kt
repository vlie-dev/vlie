//! verdict: kotlinc 2.4.20 accept h=162de4c8ebbbf823
//! tests: K10001 recursive-with-declared-type
//! expect: none
fun f(): Int = f()
