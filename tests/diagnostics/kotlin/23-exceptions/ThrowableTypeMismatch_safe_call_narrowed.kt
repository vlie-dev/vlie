//! expect: none
//! tests: K23001 safe-call-narrowed
fun f(e: Throwable?) {
    if (e?.message != null) throw e
}
