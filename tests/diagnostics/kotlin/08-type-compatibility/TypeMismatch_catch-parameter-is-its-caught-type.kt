//! verdict: kotlinc 2.4.20 reject h=6d8f141372bf3f0f INITIALIZER_TYPE_MISMATCH@6:20 INITIALIZER_TYPE_MISMATCH@17:20
fun caught(action: () -> Unit) {
    try {
        action()
    } catch (e: IllegalStateException) {
        val n: Int = e
                  // ^ K08001 catch-parameter-is-its-caught-type
    }
}

class NotFound(message: String) : Exception(message)

fun described(action: () -> Unit) {
    try {
        action()
    } catch (e: NotFound) {
        val n: Int = e.message
                  // ^^^^^^^^^ K08001 mapped-java-property-is-nullable
    }
}
