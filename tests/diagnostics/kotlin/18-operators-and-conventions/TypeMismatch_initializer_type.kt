//! verdict: kotlinc 2.4.20 reject h=b8165d06f6c2b2db INITIALIZER_TYPE_MISMATCH@15:24 INITIALIZER_TYPE_MISMATCH@23:20 INITIALIZER_TYPE_MISMATCH@24:20 INITIALIZER_TYPE_MISMATCH@27:20 INITIALIZER_TYPE_MISMATCH@28:20 INITIALIZER_TYPE_MISMATCH@48:22 INITIALIZER_TYPE_MISMATCH@51:27
open class Base {
    operator fun inc(): Derived = Derived()
    operator fun dec(): Derived = Derived()
}
class Derived : Base()

var topLevel: Base
    get() = Base()
    set(value) {}

class Holder {
    var member: Base = Base()
    fun update() {
        val x: Derived = ++member //~ K08001 initializer-type
    }
}
class Indexed {
    operator fun get(i: Int): Base = Base()
    operator fun set(i: Int, value: Base) {}
}
fun unstable(a: Indexed) {
    val x: Derived = ++topLevel //~ K08001 initializer-type
    val y: Derived = ++a[0] //~ K08001 initializer-type
    var captured = Base()
    val reset = { captured = Base() }
    val z: Derived = ++captured //~ K08001 initializer-type
    val w: Derived = --captured //~ K08001 initializer-type
    reset()
}

fun preservingCapture() {
    var captured: Base = Base()
    val reset = { captured = Derived() }
    val x: Derived = ++captured
    val y: Derived = --captured
    reset()
}

fun beforeCapture() {
    var captured: Base = Base()
    val x: Derived = ++captured
    val reset = { captured = Base() }
    reset()
}
fun postfix() {
    var value = Base()
    val old: Derived = value++ //~ K08001 initializer-type
    val narrowed: Derived = value
    var other = Base()
    val previous: Derived = other-- //~ K08001 initializer-type
    val narrowedOther: Derived = other
}
