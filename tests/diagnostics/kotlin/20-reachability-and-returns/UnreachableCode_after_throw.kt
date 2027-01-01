//! enable: K20003
fun f(e: RuntimeException): Int {
    throw e
    val x = 2
         // ^ K20003 after-throw
}
