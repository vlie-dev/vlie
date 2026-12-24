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
