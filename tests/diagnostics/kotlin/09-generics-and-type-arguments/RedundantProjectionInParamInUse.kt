class Consumer<in T>

fun f(): Consumer<in String>? = null
               // ^^^^^^^^^ K09018
