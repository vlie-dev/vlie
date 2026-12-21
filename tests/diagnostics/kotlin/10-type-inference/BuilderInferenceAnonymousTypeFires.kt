// K10009: the builder-inference type parameter solves to an anonymous-object
// type - it has no expressible name to substitute back at the call site.
open class Base

class Box<T> {
    fun set(item: T) {}
}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    val result = build {
              // ^^^^^^^ K10009
        set(object : Base() {})
    }
}
