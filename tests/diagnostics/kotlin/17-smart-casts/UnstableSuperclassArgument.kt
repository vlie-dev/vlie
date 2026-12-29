//! verdict: kotlinc 2.4.20 reject h=f807fc13d0a4a211 SMARTCAST_IMPOSSIBLE@24:42 SMARTCAST_IMPOSSIBLE@25:33
// The superclass call selects one constructor of the class it writes, and
// settles its arguments against that one.
class Holder(var name: String?)

open class Base {
    constructor(value: Any?) {
        println(value)
    }

    constructor(text: String) {
        println(text.length)
    }
}

open class Strict(val text: String)

open class Generic<T>(val value: T)

fun superclasses(holder: Holder) {
    if (holder.name != null) {
        println(object : Base(holder.name) {})
        println(object : Generic<String?>(holder.name) {})
        println(object : Generic<String>(holder.name) {}) //~ K17001 superclass-needs-smartcast
        println(object : Strict(holder.name) {}) //~ K17001 superclass-needs-smartcast
    }
}
