// K10008: the postponed receiver's own value is returned as the lambda's
// result (the builder lambda's tail expression), rather than only being used
// as the receiver of a call back into its own member set.
class Box<T> {
    fun set(item: T) {}
    fun get(): T = TODO()
}

fun <T> build(block: Box<T>.() -> T): T {
    val b = Box<T>()
    return b.block()
}

fun use() {
    val result = build {
              // ^^^^^^^ K10003
        get()
     // ^^^^^ K10008
    }
}
