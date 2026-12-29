//! verdict: kotlinc 2.4.20 reject h=59faea5559fa279c UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE@3:42
//! tests: K09012 among-multiple-bounds
fun <T> f() where T : Comparable<T>, T : String.() -> Unit = Unit
  // ^ K09012
