// K10009: the anonymous-object facet also fires when the same anonymous
// instance feeds more than one call inside the builder lambda body - the
// LUB across bindings for the same anonymous TypeId stays that anonymous
// type, it does not widen just because there is more than one binding.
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
        val anon = object : Base() {}
        set(anon)
        set(anon)
    }
}
