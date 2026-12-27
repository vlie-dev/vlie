//! verdict: kotlinc 2.4.20 reject h=e05eeecbeb1df927 UNRESOLVED_REFERENCE@18:30 SMARTCAST_IMPOSSIBLE@25:38
// A write to the value a chain starts at ends the smart cast of a property
// read through it, and a chain through a mutable property cannot smart-cast.
open class Base
class Sub : Base() {
    fun only(): Int = 1
}

class Inner(val value: Base)
class Outer(val inner: Inner)
class TextInner(val text: String?)
class Cell(var inner: TextInner)

fun rewritten(first: Outer, second: Outer): Int {
    var o = first
    if (o.inner.value is Sub) {
        o = second
        return o.inner.value.only()
            // ^ K06004
    }
    return 0
}

fun throughMutable(c: Cell): Int {
    if (c.inner.text != null) return c.inner.text.length
                                  // ^ K17001 intermediate-chain
    return 0
}
