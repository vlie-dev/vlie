//! verdict: kotlinc 2.4.20 reject h=aebe88ea24f8133d REIFIED_TYPE_PARAMETER_NO_INLINE@3:6
//! tests: K09001 non-inline-function
fun <reified T> f(x: T) {}
//   ^^^^^^^ K09001
