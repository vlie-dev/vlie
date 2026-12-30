//! verdict: kotlinc 2.4.20 accept h=0e9ea885344d9bf9
//! tests: K09007 projection-on-invariant-param
//! tests: K09018 invariant-projection
//! expect: none
class Box<T>(val value: T)

fun f(): Box<out String>? = null
