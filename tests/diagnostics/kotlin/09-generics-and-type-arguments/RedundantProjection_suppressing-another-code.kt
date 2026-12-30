//! verdict: kotlinc 2.4.20 accept h=b65df8e8c3fb0bd0 REDUNDANT_PROJECTION@6:19
//! tests: K09018 suppressing-another-code
class Consumer<in T>

@Suppress("K12012")
fun f(): Consumer<in String>? = null
//                ^^^^^^^^^ K09018 suppression-names-another-code
