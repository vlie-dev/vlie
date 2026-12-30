//! verdict: kotlinc 2.4.20 reject h=37e5ad02155762bc CONFLICTING_PROJECTION@5:19
//! tests: K09007 out-param-in-use
class Producer<out T>(val value: T)

fun f(): Producer<in String>? = null
               // ^^^^^^^^^ K09007
