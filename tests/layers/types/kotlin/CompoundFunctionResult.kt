fun <T> deferred(value: T): () -> T = { value }

fun useDeferred(): String {
    val callback = deferred("value")
    return callback()
}
