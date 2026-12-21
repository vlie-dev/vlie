class Producer<out T>(val value: T)

fun f(): Producer<in String>? = null
               // ^^^^^^^^^ K09007
