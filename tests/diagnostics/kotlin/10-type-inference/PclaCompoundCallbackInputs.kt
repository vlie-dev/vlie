//! tests: K10006 pcla-parameter-input
//! tests: K10003 pcla-nested-compound-input
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=80826189c69a4631
interface Slot<T> { fun put(value: T); fun get(): T }
fun <T> build(action: suspend Slot<T>.() -> Unit): T = TODO()
interface Base { val value: Int }
class First(override val value: Int) : Base
class Second(override val value: Int) : Base
fun widening(first: First, second: Second): Int {
    val result = build {
        put(first)
        apply { put(second) }
    }
    return result.value
}
fun nested(first: First, second: Second): Int {
    val result = build {
        this.let { it.put(first) }
        apply { put(second) }
    }
    return result.value
}
fun <T, R> collect(action: (Slot<T>) -> R): R = TODO()
fun <T, R> T.transform(action: (T) -> R): R = TODO()
fun nestedResult(first: First, second: Second): Int {
    val result = collect { slot ->
        slot.put(first)
        slot.transform {
            slot.put(second)
            slot.get()
        }
    }
    return result.value
}
