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
