//! expect: none
//! verdict: kotlinc 2.4.20 accept h=ec8cc1fd3262de64
//! tests: K10003 postponed-value-usage-basic-basic
// Passing a postponed value back to its own receiver is valid.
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
    }
}
