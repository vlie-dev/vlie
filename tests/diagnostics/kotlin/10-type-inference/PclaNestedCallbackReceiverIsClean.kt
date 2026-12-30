//! tests: K06004 pcla-nested-callback-input
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=2ef8f980e176e440
interface Slot<T> { fun get(): T; fun put(value: T) }
fun <T> build(action: suspend Slot<T>.() -> Unit): T = TODO()
fun <T> withReceiver(value: T, action: T.() -> Unit) {}
fun <T> transform(value: T, action: (T) -> T): T = TODO()
fun <T> materialize(): T = TODO()
fun requiresText(value: String) {}
class Payload(val size: Int)
fun receiverInNestedCallback(): Int {
    val result = build {
        put(Payload(1))
        withReceiver(get()) { size }
    }
    return result.size
}
fun inputFromEarlierUpperBound(): Int {
    val result = build {
        requiresText(get())
        put(transform(materialize()) { it.length.toString() })
    }
    return result.length
}
fun inputFromEarlierLowerBound(): Int {
    val result = build {
        put("text")
        transform(get()) { it.length.toString() }
    }
    return result.length
}

interface Scope<T>
interface Options<T> { fun <R> configure(action: Mapper<T, R>) }
fun interface Mapper<T, R> { fun map(input: T): R }
fun interface Config<T> { fun Options<T>.configure() }
fun <T> scope(action: Scope<T>.() -> Unit): T = TODO()
fun <T, Exact : T> Scope<T>.nested(config: Config<Exact>) {}
fun explicitSam(): Int {
    val result = scope {
        nested<Payload, Payload> { configure<Int> { it.size } }
    }
    return result.size
}

fun <T, R> T.runWith(action: (T) -> R): R = TODO()
fun <T, R> collect(action: (Slot<T>) -> R): R = TODO()
fun nestedResult(): Int {
    val value = collect { slot ->
        slot.put(Payload(1))
        slot.runWith { slot.get() }
    }
    return value.size
}
