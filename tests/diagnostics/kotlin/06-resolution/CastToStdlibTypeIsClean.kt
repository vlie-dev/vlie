//! expect: none
fun narrow(a: Any): Int {
    val s = a as String
    if (a is List<*>) {
        return 1
    }
    return when (a) {
        is Int -> a
        else -> 0
    }
}
