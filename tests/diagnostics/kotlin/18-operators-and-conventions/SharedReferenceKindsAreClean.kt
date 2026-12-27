//! expect: none
class Value {
    operator fun plus(other: Value): Value = other
    operator fun invoke(): Value = this
    operator fun component1(): Int = 1
    operator fun component2(): Int = 2
}

/** Uses [Value.plus] and [Value.invoke]. */
fun referenceKinds(value: Value): Int {
    val sum = value + value
    val (first, second) = sum()
    val callable: (Value) -> Value = value::plus
    return first + second + callable(value).component1()
}
