//! verdict: kotlinc 2.4.20 reject h=2539311ca2cef301 CONFLICTING_PROJECTION@3:15
//! tests: K09007 binary-variance
fun f(x: List<in String>) {} //~ K09007
