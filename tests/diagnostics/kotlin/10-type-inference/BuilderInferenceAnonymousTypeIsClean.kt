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
