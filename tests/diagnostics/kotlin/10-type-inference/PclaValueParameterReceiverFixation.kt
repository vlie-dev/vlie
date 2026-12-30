//! tests: K11003 pcla-value-parameter-receiver-fixed
//! verdict: kotlinc 2.5.0 reject h=bdee3f3ec8f561e3 ARGUMENT_TYPE_MISMATCH@17:18
interface Shape
class Circle : Shape {
    operator fun plus(other: Circle): Circle = this
}
class Square : Shape
interface Sink<T> {
    fun put(value: T)
    fun get(): T
}
fun <T> collect(block: (Sink<T>) -> Unit): T = TODO()
fun fixed() {
    collect { sink ->
        sink.put(Circle())
        println(sink.get() + Circle())
        sink.put(Square()) //~ K11003
    }
}
