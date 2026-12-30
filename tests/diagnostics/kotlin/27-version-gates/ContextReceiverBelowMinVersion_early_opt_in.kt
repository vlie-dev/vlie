//! tests: K27006 early-opt-in
//! language-version: 2.1
//! options: -Xcontext-parameters
//! expect: none
//! verdict: kotlinc 2.4.21 accept h=9c95066f66e3a3fb
context(value: String)
fun consume() {}
