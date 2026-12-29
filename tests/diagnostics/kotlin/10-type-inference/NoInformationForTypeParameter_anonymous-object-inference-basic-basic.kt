//! verdict: kotlinc 2.4.20 accept h=5e1f39f8c1907292
//! tests: K10003 anonymous-object-inference-basic-basic
//! expect: none
// Regression: an anonymous-object argument to an ordinary (non-generic,
// non-builder) call must never trigger the anonymous-object restriction -
// it only applies to a genuinely postponed builder-inference type
// parameter solving to an anonymous type.
open class Base

class Box {
    fun set(item: Base) {}
}

fun use() {
    val b = Box()
    b.set(object : Base() {})
}
