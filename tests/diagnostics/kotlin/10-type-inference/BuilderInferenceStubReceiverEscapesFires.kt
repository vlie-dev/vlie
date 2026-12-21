// K10008: the builder lambda's postponed receiver value escapes by being
// passed to an unrelated function - `get()` returns the receiver's own
// type parameter T (still postponed at this point), and `leak` has nothing
// to do with Box's member set.
class Box<T> {
    fun set(item: T) {}
    fun get(): T = TODO()
}

fun leak(x: Any?) {}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    val result = build {
              // ^^^^^^^ K10003
        leak(get())
          // ^^^^^ K10008
    }
}
