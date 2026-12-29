//! verdict: kotlinc 2.4.20 reject h=b22aa79e260bcfd7 UPPER_BOUND_VIOLATED@5:14
//! tests: K09006 class-bound
class Box<T : Number>(val value: T)

fun f(): Box<String>? = null
          // ^^^^^^ K09006
