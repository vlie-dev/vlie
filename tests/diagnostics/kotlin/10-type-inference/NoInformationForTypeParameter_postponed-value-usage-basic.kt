//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f60657e0845ad78a
//! tests: K10003 postponed-value-usage-basic
// Supported K2 builder inference uses the ordinary constraint solver.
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
        leak(get())
    }
}
