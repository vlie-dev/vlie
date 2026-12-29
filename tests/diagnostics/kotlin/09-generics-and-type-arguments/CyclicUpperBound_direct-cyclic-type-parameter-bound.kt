//! verdict: kotlinc 2.4.20 reject h=ebe1bd36dc5e6055 CYCLIC_GENERIC_UPPER_BOUND@3:6 CYCLIC_GENERIC_UPPER_BOUND@3:9
//! tests: K09009 direct-cyclic-type-parameter-bound
fun <T, U> f() where T : U, U : T = Unit
  // ^ K09009
     // ^ K09009
