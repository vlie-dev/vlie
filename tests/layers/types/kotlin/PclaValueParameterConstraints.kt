interface Sink<T> {
    fun put(value: T)
}
fun <T> collect(block: (Sink<T>) -> Unit): T = TODO()
fun interface Action<T> { fun accept(sink: Sink<T>) }
fun <T> collectSam(action: Action<T>): T = TODO()
fun use() {
    val ordinary = collect { owner -> owner.put("value") }
    val sam = collectSam { it.put(1) }
}
