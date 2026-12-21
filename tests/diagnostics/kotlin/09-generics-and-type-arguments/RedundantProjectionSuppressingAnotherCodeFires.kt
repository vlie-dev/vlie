class Consumer<in T>

@Suppress("K12012")
fun f(): Consumer<in String>? = null
//                ^^^^^^^^^ K09018 suppression-names-another-code
