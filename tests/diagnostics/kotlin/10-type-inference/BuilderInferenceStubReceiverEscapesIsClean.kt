// Regression: a builder lambda body that only ever feeds calls back into the
// postponed receiver's own member set must never trigger the stub-receiver
// escape restriction - `get()`'s result here is only ever passed straight
// back into `set`, another member of the same receiver, not somewhere
// unrelated.
class Box<T> {
    fun set(item: T) {}
    fun get(): T = TODO()
}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    val result = build {
        set("x")
        set(get())
         // ^^^^^ K10008
    }
}
