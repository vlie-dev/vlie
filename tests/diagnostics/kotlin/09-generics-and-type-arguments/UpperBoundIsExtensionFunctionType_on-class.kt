//! verdict: kotlinc 2.4.20 reject h=ea9db0a66f1419c5 UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE@3:15
//! tests: K09012 on-class
class Box<T : Int.() -> Unit>(val value: T)
       // ^ K09012
