//! verdict: kotlinc 2.4.20 reject h=f1f6d221edab26ed WRONG_NUMBER_OF_TYPE_ARGUMENTS@5:13
//! tests: K09002 wrong-arity-on-user-type
class Box<T>

fun f(b: Box<Int, String>) {}
         // ^^^^^^^^^^^^^ K09002
