//! verdict: kotlinc 2.5.0 accept h=38aa9aa146b65ba7
//! expect: none
interface Sink<T> {
    fun get(): T
    fun put(value: T)
}

fun <T> build(block: Sink<T>.() -> Unit): T = TODO()

fun useReceiver(): Int {
    val result = build {
        put("text")
        val first = get()
        first.length
        get().substring(0)
    }
    return result.length
}

fun expectedOnly(): String {
    val values: List<String> = buildList {
        val copy = this
        copy.size
    }
    return values.first()
}
