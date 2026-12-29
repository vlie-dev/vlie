//! tests: K27006 legacy-receiver-without-opt-in
//! language-version: 2.3
//! verdict: kotlinc 2.4.20 reject h=e752f4309b305a4d CONTEXT_RECEIVERS_DEPRECATED@4:1 UNSUPPORTED_FEATURE@4:1
context(String) //~ K27006 legacy-receiver-without-opt-in
fun consume() {}
