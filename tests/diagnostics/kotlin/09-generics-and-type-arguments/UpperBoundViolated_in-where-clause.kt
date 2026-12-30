//! verdict: kotlinc 2.4.20 reject h=9b8a121a07b4628a UPPER_BOUND_VIOLATED@5:14
//! tests: K09006 in-where-clause
class Box<T>(val value: T) where T : Number, T : Comparable<T>

fun f(): Box<String>? = null
          // ^^^^^^ K09006
