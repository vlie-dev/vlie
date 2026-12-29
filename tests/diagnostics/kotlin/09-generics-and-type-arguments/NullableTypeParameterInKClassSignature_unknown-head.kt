//! verdict: kotlinc 2.4.20 reject h=d324ef6eb271227b UNRESOLVED_REFERENCE@3:10
//! tests: K09013 unknown-head
fun f(x: Missing<String?>) {} //~ K06001
