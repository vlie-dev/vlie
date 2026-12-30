//! tests: K27006 opt-in-2-2
//! language-version: 2.2
//! options: -Xcontext-parameters
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=aec6536866e8b449
context(value: String)
fun consume() {}
