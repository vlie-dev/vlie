//! tests: K27006 legacy-opt-in
//! language-version: 2.1
//! options: -Xcontext-receivers
//! expect: none
//! verdict: kotlinc 2.4.21 reject h=a870037d15957a35 CONTEXT_RECEIVERS_DEPRECATED@6:1
context(String)
fun consume() {}
