//! expect: none
fun checkNotNull(value: Any?): Any = value ?: error("null")
fun requireNotNull(value: Any?): Any = value ?: error("null")

fun useCheckNotNull(x: String?): Int {
    checkNotNull(x)
    return x.length
}

fun useRequireNotNull(y: String?): Int {
    requireNotNull(y)
    return y.length
}
