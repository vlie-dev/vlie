//! verdict: kotlinc 2.4.20 reject h=3525286d1a9a9635 UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE@3:23
//! tests: K09012 on-function
fun <T> f() where T : String.() -> Unit = Unit
  // ^ K09012
