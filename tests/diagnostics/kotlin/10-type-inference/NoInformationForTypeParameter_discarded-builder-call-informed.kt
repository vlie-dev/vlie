//! verdict: kotlinc 2.4.20 accept h=5ae4a99d02ca940a
//! tests: K10003 discarded-builder-call-informed
//! expect: none
class Box<T> {
    fun set(item: T) {}
}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    build { set(1) }
}

fun explicitReturn(): Box<Int> {
    return build { }
}

val lambda: () -> Box<Int> = { build { } }
fun expression(): Box<Int> = build { }
