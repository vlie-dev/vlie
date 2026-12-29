//! verdict: kotlinc 2.4.20 accept h=89f11adde2af4e97 REDUNDANT_PROJECTION@6:19 REDUNDANT_PROJECTION@8:19
//! tests: K09018 suppressed-by-comment
class Consumer<in T>

// noinspection K09018
fun f(): Consumer<in String>? = null

fun g(): Consumer<in String>? = null
//                ^^^^^^^^^ K09018 unsuppressed-sibling
