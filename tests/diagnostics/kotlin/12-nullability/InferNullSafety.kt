//! expect: none
fun nullable(): String? = null

fun nonNull(): String = "hello"

fun nullCoalesce(x: String?): String = x ?: "default"

fun smartCast(x: Any?): Int {
    if (x is Int) {
        return x
    }
    return 0
}
