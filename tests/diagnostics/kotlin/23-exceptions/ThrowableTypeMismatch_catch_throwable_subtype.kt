//! expect: none
//! tests: K23001 catch-throwable-subtype
fun message(action: () -> Unit): String? =
    try {
        action()
        null
    } catch (e: IllegalStateException) {
        e.message
    }

fun described(action: () -> Unit): String {
    try {
        action()
    } catch (e: Throwable) {
        return e.toString()
    }
    return "none"
}

class Runner {
    fun run(action: () -> Unit): Int =
        try {
            action()
            0
        } catch (failure: RuntimeException) {
            failure.message?.length ?: 0
        }
}
