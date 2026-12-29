//! verdict: kotlinc 2.4.20 reject h=e1d51c7a0956efd8 BOUNDS_NOT_ALLOWED_IF_BOUNDED_BY_TYPE_PARAMETER@5:30
//! tests: K09011 bounded-by-type-parameter-with-additional-bound
open class A

fun <T, U : T> f() where U : A = Unit
     // ^ K09011
