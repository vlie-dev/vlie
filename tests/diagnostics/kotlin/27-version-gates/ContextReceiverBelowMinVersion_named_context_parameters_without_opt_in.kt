//! tests: K27006 report-once
//! tests: K27006 named-context-parameters-without-opt-in
//! tests: K27006 below-stable
//! language-version: 2.3
//! verdict: kotlinc 2.4.20 reject h=9482caf667635eda UNSUPPORTED_FEATURE@6:1
context(value: String) //~ K27006 named-context-parameters-without-opt-in
fun consume() {}
