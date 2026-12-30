//! tests: K10003 receiver-invoked-value
//! verdict: kotlinc 2.4.20 reject h=a9df09daa42f5e94 FUNCTION_EXPECTED@24:39
// A smart cast of a property holds for the receiver whose property the guard
// reads, also where a nearer receiver of the same class has one that can't be
// called.
class Box<T>
fun <T> box(): Box<T> = Box()
interface Marker
interface StringSink {
    operator fun invoke(k: Box<String>): Int
}

class Holder(val sink: Marker) {
    fun aroundLiteral(inner: Holder, c: Boolean) {
        if (sink is StringSink) with(inner) { sink(if (c) box() else box()) }
    }
    fun Holder.aroundExtension(c: Boolean) {
        if (this@Holder.sink is StringSink) sink(if (c) box() else box())
    }
    fun aroundObject(c: Boolean) = if (sink is StringSink) object {
        fun Holder.send(): Int = sink(if (c) box() else box())
    } else null
    fun other(inner: Holder, k: Box<String>) {
        if (sink is StringSink) inner.sink(k)
                             // ^^^^^^^^^^^^^ K06007 value-callee
    }
}
fun Holder.extended(inner: Holder, c: Boolean) {
    if (sink is StringSink) with(inner) { sink(if (c) box() else box()) }
}
fun literals(outer: Holder, inner: Holder, c: Boolean) = with(outer) {
    if (sink is StringSink) with(inner) { sink(if (c) box() else box()) }
}
fun innerLiteral(outer: Holder, inner: Holder, c: Boolean) = with(outer) {
    with(inner) { if (sink is StringSink) sink(if (c) box() else box()) }
}

// The receiver itself is what a smart cast gives the property.
open class Base {
    fun send(c: Boolean) {
        if (this is Derived && sink is StringSink) sink(if (c) box() else box())
    }
}
class Derived(val sink: Marker) : Base()
fun Base.sendExtended(c: Boolean) {
    if (this is Derived && sink is StringSink) sink(if (c) box() else box())
}
fun sendLiteral(base: Base, c: Boolean) = with(base) {
    if (this is Derived && sink is StringSink) sink(if (c) box() else box())
}

// Each receiver of a generic class has its own type arguments.
class One
class Generic<T>(val f: (T) -> List<T>) {
    fun Generic<One>.nearer(o: One): List<One> = f(o)
    fun Generic<One>.further(t: T): List<T> = f(t)
}
