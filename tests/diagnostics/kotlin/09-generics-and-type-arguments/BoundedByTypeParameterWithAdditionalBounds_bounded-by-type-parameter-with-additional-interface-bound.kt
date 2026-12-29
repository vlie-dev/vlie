//! verdict: kotlinc 2.4.20 reject h=d32a55b81e4c8e11 BOUNDS_NOT_ALLOWED_IF_BOUNDED_BY_TYPE_PARAMETER@5:30
//! tests: K09011 bounded-by-type-parameter-with-additional-interface-bound
interface I

fun <T, U : T> g() where U : I = Unit
     // ^ K09011
