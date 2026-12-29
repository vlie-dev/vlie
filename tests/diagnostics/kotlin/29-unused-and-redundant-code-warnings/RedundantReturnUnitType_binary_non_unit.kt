//! tests: K29005 binary-non-unit
//! options: -Wextra
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=445ab4d06e45f18f
fun f(): java.lang.StringBuilder { return java.lang.StringBuilder() }
