//! verdict: kotlinc 2.5.0 accept h=fae3b100c8562a58 REDUNDANT_PROJECTION@3:15
//! tests: K09018 binary-variance
fun f(x: List<out String>) {} //~ K09018
