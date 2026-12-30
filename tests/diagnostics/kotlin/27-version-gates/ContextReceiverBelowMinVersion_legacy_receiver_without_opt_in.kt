//! tests: K27006 legacy-receiver-without-opt-in
//! language-version: 2.3
//! verdict: kotlinc 2.5.0 reject h=3cb1f962403f84ae UNSUPPORTED_FEATURE@4:1
context(String) //~ K27006 legacy-receiver-without-opt-in
fun consume() {}
