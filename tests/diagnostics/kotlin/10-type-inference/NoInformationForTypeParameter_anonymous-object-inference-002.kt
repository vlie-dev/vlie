//! expect: none
//! verdict: kotlinc 2.4.20 accept h=631d57113173abfe
//! tests: K10003 anonymous-object-inference-002
// Supported K2 builder inference uses the ordinary constraint solver.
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
        val anon = object : Base() {}
        set(anon)
        set(anon)
    }
}
