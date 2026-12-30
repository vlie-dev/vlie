//! verdict: kotlinc 2.5.0 accept h=ee7a60b22baf5fc1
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

fun receiverForms() {
    build {
        put("text")
        val combined = get() + "!"
        val first = get()[0]
        for (c in get()) { c.code }
        val present = 't' in get()
    }
}
