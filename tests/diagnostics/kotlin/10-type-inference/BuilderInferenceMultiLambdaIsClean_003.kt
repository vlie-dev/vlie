//! expect: none
// A single builder-shaped lambda argument used as a bare, discarded-result
// call (no expected-type context at all). The multi-lambda restriction is
// about *counting* builder-shaped lambda arguments, so a single one must
// never fire it, regardless of whether an expected-type context is present.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    build { }
}
