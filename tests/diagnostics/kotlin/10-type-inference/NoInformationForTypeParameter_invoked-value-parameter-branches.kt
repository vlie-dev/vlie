//! verdict: kotlinc 2.4.20 accept h=d5d83b62dd619bc6
//! expect: none
//! tests: K10003 invoked-value-parameter
// Every argument of the call of a value takes its expected type from the
// value's `invoke`, however the value is reached. The branches of an argument
// need it, because nothing else says what `box()` is a box of.
class Box<T>
fun <T> box(): Box<T> = Box()

class Sink<K> {
    operator fun invoke(k: K) {}
}
class Counted<K> {
    operator fun invoke(n: Int, k: K) {}
}

fun branches(sink: Sink<Box<String>>, known: Box<String>?, c: Boolean) {
    sink(if (c) box() else box())
    sink(when { c -> box() else -> box() })
    sink(known ?: box())
    sink(try { box() } finally { })
}
fun mapped(sink: Counted<Box<String>>, c: Boolean) {
    sink(1, if (c) box() else box())
    sink(k = if (c) box() else box(), n = 1)
}
fun functions(f: (Box<String>) -> Unit, g: Int.(Box<String>) -> Unit, c: Boolean) {
    f(if (c) box() else box())
    g(1, if (c) box() else box())
    1.g(if (c) box() else box())
}
fun implicitIt(all: List<(Box<String>) -> Unit>, c: Boolean) {
    all.forEach { it(if (c) box() else box()) }
}

class Holder(val sink: Sink<Box<String>>, val f: (Box<String>) -> Unit) {
    fun own(c: Boolean) {
        sink(if (c) box() else box())
        this.f(if (c) box() else box())
    }
}
fun Holder.extended(c: Boolean) {
    sink(if (c) box() else box())
    f(if (c) box() else box())
}
fun members(holder: Holder, c: Boolean) {
    holder.sink(if (c) box() else box())
    holder.f(if (c) box() else box())
    with(holder) {
        sink(if (c) box() else box())
        f(if (c) box() else box())
    }
}
fun <A> anonymous(c: Boolean): Any = object {
    private val sink = Sink<Box<A>>()
    fun send() {
        sink(if (c) box() else box())
    }
}

// The value of a property has a bounded type parameter for its type, takes its
// receiver from the scope, or has the name of a function of another shape.
class Shaped<S>(val sink: S, val f: Sink<Box<String>>, val g: Int.(Box<String>) -> Unit) {
    fun f() {}
}
fun <S : Sink<Box<String>>> bounded(shaped: Shaped<S>, all: List<S>, c: Boolean) {
    shaped.sink(if (c) box() else box())
    all.forEach { it(if (c) box() else box()) }
}
fun shapes(shaped: Shaped<String>, c: Boolean) {
    shaped.f(if (c) box() else box())
    with(shaped) {
        f(if (c) box() else box())
        g(2, if (c) box() else box())
        with(1) { g(if (c) box() else box()) }
    }
}

// A smart cast gives the value its `invoke`.
interface Marker
interface StringSink {
    operator fun invoke(k: Box<String>): Int
}
fun smartCast(shaped: Shaped<Marker>, value: Marker, all: List<Marker>, c: Boolean) {
    if (shaped.sink is StringSink) shaped.sink(if (c) box() else box())
    if (value is StringSink) value(if (c) box() else box())
    all.forEach { if (it is StringSink) it(if (c) box() else box()) }
    with(shaped) { if (sink is StringSink) sink(if (c) box() else box()) }
}
class Kept(val sink: Marker) {
    fun member(c: Boolean) {
        if (sink is StringSink) sink(if (c) box() else box())
    }
}
fun Kept.extended(c: Boolean) {
    if (sink is StringSink) sink(if (c) box() else box())
}
