// K10008: the postponed value escapes indirectly, through a local variable
// bound inside the lambda before being passed to an unrelated function - the
// escape check follows the value through the local, not just a direct
// argument expression.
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
        val v = get()
        leak(v)
          // ^ K10008
    }
}
