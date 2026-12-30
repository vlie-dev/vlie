class Value {
    operator fun plus(other: Value): Value = other
    operator fun invoke(): Value = this
    operator fun component1(): Int = 1
    operator fun component2(): Int = 2
    operator fun iterator(): Cursor = Cursor()
    operator fun provideDelegate(receiver: Any?, property: Any): Value = this
    operator fun getValue(receiver: Any?, property: Any): Int = 1
    operator fun setValue(receiver: Any?, property: Any, value: Int) {}
}

class Cursor {
    operator fun hasNext(): Boolean = false
    operator fun next(): Int = 1
}

fun consume(value: Value) {
    value + value
    value()
    val (first, second) = value
    for (element in value) {}
    var delegated: Int by Value()
    delegated = 2
    val callable: (Value) -> Value = value::plus
}
