//! tests: K21003 extension-assign-operator
//! expect: none
class Box
interface Sink<T> {
    operator fun plusAssign(value: T)
}
class Derived : Sink<Int> {
    override fun plusAssign(value: Int) {}
}
fun derived(): Derived = Derived()
operator fun Box.plusAssign(x: Int) {}
fun box(): Box = Box()

fun add() {
    box() += 1
    derived() += 2
}
