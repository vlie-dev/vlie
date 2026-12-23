import kotlin.properties.ReadOnlyProperty
import kotlin.reflect.KProperty

// Kotlin interfaces read from the standard library's class files: a lambda
// converts to the `fun interface` `ReadOnlyProperty`, and stays a function
// against `Comparable` and `Iterable`, declared without `fun`, which kotlinc
// rejects though each has one abstract method.
fun funInterface() {
    val property: ReadOnlyProperty<Any?, Int> = { thisRef: Any?, prop: KProperty<*> -> 1 }
}

fun withoutFun() {
    val order: Comparable<Int> = { other: Int -> 0 }
    val numbers: Iterable<Int> = { listOf(1).iterator() }
}
