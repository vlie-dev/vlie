//! verdict: kotlinc 2.4.20 accept h=79256aece316b67e
//! tests: K09006 upper-bound-satisfied
//! expect: none
class Box<T : Number>(val value: T)

fun f(): Box<Int>? = null
