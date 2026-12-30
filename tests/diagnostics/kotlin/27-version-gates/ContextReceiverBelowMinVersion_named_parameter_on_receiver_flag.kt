//! tests: K27006 named-parameter-on-receiver-flag
//! language-version: 2.2
//! options: -Xcontext-receivers
//! verdict: kotlinc 2.5.0 reject h=c6bb04b53eef09b4 UNSUPPORTED_FEATURE@5:1
context(value: String) //~ K27006 named-parameter-on-receiver-flag
fun consume() {}
