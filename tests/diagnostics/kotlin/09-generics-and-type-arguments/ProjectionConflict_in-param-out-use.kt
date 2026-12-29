//! verdict: kotlinc 2.4.20 reject h=ca532bbc4ee33f05 CONFLICTING_PROJECTION@5:19
//! tests: K09007 in-param-out-use
class Consumer<in T>

fun f(): Consumer<out String>? = null
               // ^^^^^^^^^^ K09007
