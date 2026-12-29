//! verdict: kotlinc 2.4.20 accept h=b0742ee7ad752d0c REDUNDANT_PROJECTION@5:19
//! tests: K09018 out-param-out-use
class Producer<out T>(val value: T)

fun f(): Producer<out String>? = null
               // ^^^^^^^^^^ K09018
