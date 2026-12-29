//! expect: none
//! tests: K23001 elvis-narrowed
fun f(e: Throwable?) {
    e ?: return
    throw e
}
