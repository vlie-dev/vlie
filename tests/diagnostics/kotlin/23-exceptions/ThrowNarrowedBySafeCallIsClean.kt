//! expect: none
fun f(e: Throwable?) {
    if (e?.message != null) throw e
}
