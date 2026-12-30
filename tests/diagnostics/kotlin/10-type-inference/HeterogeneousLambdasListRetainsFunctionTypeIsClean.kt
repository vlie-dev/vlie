//! expect: none
//! verdict: kotlinc 2.5.0 accept h=91567b33483a6c07 RETURN_VALUE_NOT_USED@12:9
class Queue<T>(private val item: T) {
    fun take(): T = item
    fun remove(): Boolean = true
    fun clear() {}
}

fun runAll(queue: Queue<String>) {
    val actions = listOf({ queue.take() }, { queue.remove() }, { queue.clear() })
    for (action in actions) {
        action()
    }
}
