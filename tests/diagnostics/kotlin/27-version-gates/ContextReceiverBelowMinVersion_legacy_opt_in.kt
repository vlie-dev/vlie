//! tests: K27006 legacy-opt-in
//! language-version: 2.1
//! options: -Xcontext-receivers
//! expect: none
//! verdict: kotlinc 2.4.20 reject h=a9cb53c4a187113f CONTEXT_RECEIVERS_DEPRECATED@6:1
context(String)
fun consume() {}
