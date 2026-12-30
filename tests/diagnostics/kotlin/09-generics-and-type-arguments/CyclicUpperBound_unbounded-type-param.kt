//! verdict: kotlinc 2.5.0 accept h=b5e86e4a3e5ebc2b
//! tests: K09009 unbounded-type-param
//! expect: none
class Box<T>(val value: T)

fun f(): Box<String>? = null
