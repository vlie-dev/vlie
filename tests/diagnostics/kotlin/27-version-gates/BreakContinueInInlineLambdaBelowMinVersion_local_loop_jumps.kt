//! tests: K27013 local-loop-jumps
//! language-version: 2.1
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e1346ab793d3a87d
fun f() { for (i in 0..10) { if (i == 0) continue; if (i == 1) break } }
