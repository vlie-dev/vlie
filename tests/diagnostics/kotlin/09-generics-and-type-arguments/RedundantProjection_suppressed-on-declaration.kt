//! verdict: kotlinc 2.4.20 accept h=0a76ddb30f035ad2 REDUNDANT_PROJECTION@6:19 REDUNDANT_PROJECTION@8:19
//! tests: K09018 suppressed-on-declaration
class Consumer<in T>

@Suppress("K09018")
fun f(): Consumer<in String>? = null

fun g(): Consumer<in String>? = null
//                ^^^^^^^^^ K09018 unsuppressed-sibling
