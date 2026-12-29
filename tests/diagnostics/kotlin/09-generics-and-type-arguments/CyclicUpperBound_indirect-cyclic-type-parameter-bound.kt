//! verdict: kotlinc 2.4.20 reject h=05d59a6f66da79aa CYCLIC_GENERIC_UPPER_BOUND@3:6 CYCLIC_GENERIC_UPPER_BOUND@3:9 CYCLIC_GENERIC_UPPER_BOUND@3:12
//! tests: K09009 indirect-cyclic-type-parameter-bound
fun <T, U, V> f() where T : U, U : V, V : T = Unit
  // ^ K09009
     // ^ K09009
        // ^ K09009
