//! expect: none
//! tests: K23001 this-narrowed
fun Throwable?.f() {
    if (this != null) throw this
}

fun g(e: Throwable?) {
    with(e ?: return) { throw this }
}
