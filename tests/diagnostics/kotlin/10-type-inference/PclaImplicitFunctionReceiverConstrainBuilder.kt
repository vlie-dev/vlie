//! tests: K10003 pcla-function-value-receiver
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=ab9968a5217ade66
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
