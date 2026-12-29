//! tests: K27006 early-opt-in
//! language-version: 2.1
//! options: -Xcontext-parameters
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=573e4dab330b84a4
context(value: String)
fun consume() {}
