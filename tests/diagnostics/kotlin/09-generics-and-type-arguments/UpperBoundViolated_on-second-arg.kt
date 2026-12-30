//! verdict: kotlinc 2.4.20 reject h=29e8c741f1933e8c UPPER_BOUND_VIOLATED@5:23
//! tests: K09006 on-second-arg
class Pair<A, B : Number>(val first: A, val second: B)

fun f(): Pair<String, String>? = null
                   // ^^^^^^ K09006
