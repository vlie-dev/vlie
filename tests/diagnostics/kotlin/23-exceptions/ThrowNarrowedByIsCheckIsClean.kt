//! expect: none
fun f(e: Any) {
    check(e is Exception)
    throw e
}

fun g(e: Throwable?) {
    val x = e
    if (x is RuntimeException || x is Error) throw x
}
