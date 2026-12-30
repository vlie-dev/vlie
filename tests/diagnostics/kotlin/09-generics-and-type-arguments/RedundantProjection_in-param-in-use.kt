//! verdict: kotlinc 2.4.20 accept h=e21bae386fb15fc8 REDUNDANT_PROJECTION@5:19
//! tests: K09018 in-param-in-use
class Consumer<in T>

fun f(): Consumer<in String>? = null
               // ^^^^^^^^^ K09018
