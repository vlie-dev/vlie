//! verdict: kotlinc 2.4.20 reject h=b44b59d47f271ae0 ONLY_ONE_CLASS_BOUND_ALLOWED@6:30
//! tests: K09008 two-class-bounds-on-function-type-param
open class A
open class B

fun <T> f() where T : A, T : B = Unit
  // ^ K09008
