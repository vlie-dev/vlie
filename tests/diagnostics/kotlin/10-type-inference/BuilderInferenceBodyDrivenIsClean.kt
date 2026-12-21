//! expect: none
// Body-driven builder inference with no expected-type context at all: the
// call's own type parameter T has zero argument-derived bindings and zero
// expected-context bindings, so it is a genuine PCLA postponed variable -
// solved here purely from what the lambda body calls against it.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    val result = build { set("x") }
}
