//! expect: none
fun Throwable?.f() {
    if (this != null) throw this
}

fun g(e: Throwable?) {
    with(e ?: return) { throw this }
}
