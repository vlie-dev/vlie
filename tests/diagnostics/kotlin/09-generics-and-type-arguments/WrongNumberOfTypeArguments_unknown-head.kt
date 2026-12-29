//! verdict: kotlinc 2.4.20 reject h=0f0e77991f80ec89 UNRESOLVED_REFERENCE@7:10
//! tests: K09002 unknown-head
//! tests: K09003 unknown-head
//! tests: K09006 unknown-head
//! tests: K09007 unknown-head
//! tests: K09018 unknown-head
fun f(x: Missing<String>?) {} //~ K06001
