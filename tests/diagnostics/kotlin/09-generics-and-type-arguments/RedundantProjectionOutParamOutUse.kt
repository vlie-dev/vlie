class Producer<out T>(val value: T)

fun f(): Producer<out String>? = null
               // ^^^^^^^^^^ K09018
