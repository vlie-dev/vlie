//! verdict: kotlinc 2.5.0 reject h=1b25f95a5f505e9f CYCLIC_GENERIC_UPPER_BOUND@3:6 CYCLIC_GENERIC_UPPER_BOUND@3:12 CYCLIC_GENERIC_UPPER_BOUND@7:6 CYCLIC_GENERIC_UPPER_BOUND@7:12
//! tests: K09009 cycle-through-second-sibling
fun <A, B, C> second() where A : B, A : C, C : A {}
  // ^ K09009
        // ^ K09009

fun <A, B, C> afterAnInterface() where A : Face, A : C, C : A {}
  // ^ K09009
        // ^ K09009

fun <A, B : A, C : B> chain() {}

interface Face
