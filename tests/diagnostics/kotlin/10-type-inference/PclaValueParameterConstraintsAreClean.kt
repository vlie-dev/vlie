//! tests: K11003 pcla-value-parameter-receiver-compatible
//! tests: K10006 pcla-parameter-input
//! tests: K06004 pcla-value-parameter-resolves-receiver
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=0e27ce5eb5cc21e4
interface Sink<T> {
    fun put(value: T)
    fun get(): T
}
fun <T> collect(block: (Sink<T>) -> Unit): T = TODO()
fun useSink(value: Sink<String>) {}
fun namedParameter(): Int {
    val result = collect { owner -> owner.put("value") }
    return result.length
}
fun implicitParameter(): Int {
    val result = collect { useSink(it) }
    return result.length
}
interface Common { fun shared(): Int }
class First : Common {
    override fun shared() = 1
    operator fun plus(other: First): First = this
}
class Second : Common { override fun shared() = 2 }
fun noReceiverFixation(): Int {
    val result = collect { owner ->
        owner.put(First())
        println(owner.get() === First())
        println("value: ${owner.get()}")
        owner.put(Second())
    }
    return result.shared()
}
fun Sink<String>.addText() { put("text") }
fun extensionConstraint(): Int {
    val result = collect { owner -> owner.addText() }
    return result.length
}
fun <T> suspendCollect(block: suspend (Sink<T>) -> Unit): T = TODO()
fun suspendInput(): Int {
    val result = suspendCollect { useSink(value = it) }
    return result.length
}
fun <T> combine(first: (Sink<T>) -> Unit, second: (Sink<T>) -> Unit): T = TODO()
fun multiple(): Int {
    val result = combine({ it.put(First()) }, { it.put(Second()) })
    return result.shared()
}
fun interface Action<T> { fun accept(sink: Sink<T>) }
fun <T> collectSam(action: Action<T>): T = TODO()
fun samInput(): Int {
    val result = collectSam { it.put("text") }
    return result.length
}
fun fixedCompatible(): Int {
    val result = collect { owner ->
        owner.put(First())
        println(owner.get() + First())
        owner.put(First())
    }
    return result.shared()
}
