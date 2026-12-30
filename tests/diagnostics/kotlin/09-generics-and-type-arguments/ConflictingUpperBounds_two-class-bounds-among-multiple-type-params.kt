//! verdict: kotlinc 2.4.20 reject h=a6df4f3539a445f2 ONLY_ONE_CLASS_BOUND_ALLOWED@6:37
//! tests: K09008 two-class-bounds-among-multiple-type-params
open class A
open class B

fun <T, U : A> f() where T : A, T : B = Unit
  // ^ K09008
