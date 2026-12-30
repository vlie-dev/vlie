//! tests: K10003 pcla-function-value-receiver
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=f6559c09e683bd72
interface Sink<T> {
    fun put(value: T)
}
fun <T> build(block: Sink<T>.() -> Unit): T = TODO()
fun applyReceiver(action: Sink<String>.() -> Unit): Int {
    val result = build { action() }
    return result.length
}
fun explicitReceiver(action: Sink<String>.() -> Unit): Int {
    val result = build { this.action() }
    return result.length
}
fun writtenArgument(action: Sink<String>.() -> Unit): Int {
    val result = build { action(this) }
    return result.length
}
class Owner(val action: Sink<String>.() -> Unit) {
    fun property(): Int {
        val result = build { action() }
        return result.length
    }
}

fun localExplicit(): Int {
    fun Sink<String>.action() {}
    val result = build { this.action() }
    return result.length
}
fun localImplicit(): Int {
    fun Sink<String>.action() {}
    val result = build { action() }
    return result.length
}
fun localOperator(): Int {
    operator fun Sink<String>.plus(value: Int) {}
    val result = build { this + 1 }
    return result.length
}
interface Producer<out T> { fun get(): T }
fun <T> produce(block: Producer<T>.() -> Unit): T = TODO()
fun Producer<String>.text() {}
fun covariant(): Int {
    val result = produce { text() }
    return result.length
}
interface Consumer<in T> { fun put(value: T) }
fun <T> consume(block: Consumer<T>.() -> Unit): T = TODO()
fun Consumer<String>.text() {}
fun contravariant(): Int {
    val result = consume { text() }
    return result.length
}
