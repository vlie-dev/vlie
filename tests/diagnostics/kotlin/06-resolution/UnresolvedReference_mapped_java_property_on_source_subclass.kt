//! verdict: kotlinc 2.4.20 accept h=2f0117bb42b96fdd
//! tests: K06004 mapped-java-property-on-source-subclass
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
