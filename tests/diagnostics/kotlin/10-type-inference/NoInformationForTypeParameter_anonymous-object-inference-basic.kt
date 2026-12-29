//! expect: none
//! verdict: kotlinc 2.4.20 accept h=d8037a73702876f2
//! tests: K10003 anonymous-object-inference-basic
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
        set(object : Base() {})
    }
}
