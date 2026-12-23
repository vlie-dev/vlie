//! expect: none
// kotlinc reports nothing at a comparison, an iteration, a destructuring
// declaration or a delegated property: only the operators' own functions
// carry the omitted return types.
class V(private val size: Int) {
    operator fun compareTo(o: V) = size
    operator fun component1() = size
    operator fun iterator() = listOf(size).iterator()
    operator fun getValue(thisRef: Any?, property: kotlin.reflect.KProperty<*>) = size
}
val delegated by V(1)
val typed: Int by V(1)
fun compared(x: V): Boolean = x < x
fun iterated(x: V) {
    for (e in x) {
        println(e)
    }
}
fun destructured(x: V) {
    val (p) = x
    println(p)
}
