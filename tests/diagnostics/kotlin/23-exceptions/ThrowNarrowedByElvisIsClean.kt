//! expect: none
fun f(e: Throwable?) {
    e ?: return
    throw e
}
