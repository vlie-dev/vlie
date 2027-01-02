//! verdict: kotlinc 2.5.0 reject h=5830fada0da788fe CYCLIC_GENERIC_UPPER_BOUND@3:6 CYCLIC_GENERIC_UPPER_BOUND@3:9 BOUNDS_NOT_ALLOWED_IF_BOUNDED_BY_TYPE_PARAMETER@3:47 CYCLIC_GENERIC_UPPER_BOUND@8:6 CYCLIC_GENERIC_UPPER_BOUND@8:9
//! tests: K09011 rest-of-cycle
fun <A, B, C> cycle() where A : B, B : C, B : A {}
  // ^ K09009
     // ^ K09009
     // ^ K09011

fun <A, B> whole() where A : B, B : A, A : Number {}
  // ^ K09009
     // ^ K09009
