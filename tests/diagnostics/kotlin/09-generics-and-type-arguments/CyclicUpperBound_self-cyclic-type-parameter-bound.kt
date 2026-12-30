//! verdict: kotlinc 2.4.20 reject h=8ac0e9a047dca267 CYCLIC_GENERIC_UPPER_BOUND@3:6
//! tests: K09009 self-cyclic-type-parameter-bound
fun <T> f() where T : T = Unit
  // ^ K09009
