class Consumer<in T>

fun f(): Consumer<out String>? = null
               // ^^^^^^^^^^ K09007
