//! tests: K29002 read-after-write
//! tests: K29003 read-after-write
//! tests: K29004 initializer-read
//! options: -Wextra
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=5e5c5cfe4b40125a
fun f(): Int { var x = 1; x += 2; return x }
