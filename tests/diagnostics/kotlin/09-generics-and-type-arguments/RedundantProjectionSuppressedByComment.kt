class Consumer<in T>

// noinspection K09018
fun f(): Consumer<in String>? = null

fun g(): Consumer<in String>? = null
//                ^^^^^^^^^ K09018 unsuppressed-sibling
