//! expect: none
//! verdict: kotlinc 2.4.20 accept h=d97f2d9e7b8d3a8a
//! tests: K17001 stable-path
// A property read through a chain of stable values, `o.inner.text` or
// `this.outer.inner.text`, keeps the smart cast a check on the same chain
// gives it, including inside a nested class capturing an immutable root.
open class Base
class Sub : Base() {
    fun only(): Int = 1
}

fun takeString(s: String): Int = s.length

class Inner(val text: String?, val value: Base)
class Outer(val inner: Inner, val any: Any)

fun nested(o: Outer): Int {
    if (o.inner.text != null) return takeString(o.inner.text)
    if (o.inner.value is Sub) return o.inner.value.only()
    if (o.any is String) {
        val s: String = o.any
        return s.length
    }
    return 0
}

class Holder(val outer: Outer) {
    fun read(): Int {
        if (outer.inner.text == null) return 0
        return takeString(outer.inner.text) + takeString(this.outer.inner.text)
    }

    fun readSubtype(): Int {
        if (outer.inner.value !is Sub) return 0
        return outer.inner.value.only() + this.outer.inner.value.only()
    }
}

fun local(): Int {
    var o = Outer(Inner("a", Sub()), 1)
    o = Outer(Inner(null, Base()), 2)
    if (o.inner.text != null) return takeString(o.inner.text)
    if (o.inner.value is Sub) return o.inner.value.only()
    return 0
}

fun captured(o: Outer): Any {
    if (o.inner.text == null) return 0
    if (o.inner.value !is Sub) return 0
    return object {
        fun len(): Int = takeString(o.inner.text) + o.inner.value.only()
    }
}
