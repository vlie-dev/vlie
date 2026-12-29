//! verdict: kotlinc 2.4.20 reject h=ba9b961e90856c93 VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED@3:6 VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED@6:6
//! tests: K09004 variance-on-function-type-parameter
fun <out T> pick(x: T): T = x
  // ^^^ K09004

fun <in T> consume(x: T) {}
  // ^^ K09004
