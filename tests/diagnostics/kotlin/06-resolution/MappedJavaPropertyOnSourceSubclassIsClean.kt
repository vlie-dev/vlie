//! expect: none
class NotFound(message: String, val hint: String? = null) : Exception(message)

class Fatal : IllegalStateException("fatal")

fun described(e: NotFound): String = (e.message ?: "none") + e.hint

fun message(e: Fatal): String? = e.message

fun cause(e: Fatal): Throwable? = e.cause

fun handled(action: () -> Unit): String? =
    try {
        action()
        null
    } catch (e: NotFound) {
        e.message
    }
