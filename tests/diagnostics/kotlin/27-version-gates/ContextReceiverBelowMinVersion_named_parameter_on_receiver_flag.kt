//! tests: K27006 named-parameter-on-receiver-flag
//! language-version: 2.2
//! options: -Xcontext-receivers
//! verdict: kotlinc 2.4.20 reject h=eef1cdb80858d24f
context(value: String) //~ K27006 named-parameter-on-receiver-flag
fun consume() {}
