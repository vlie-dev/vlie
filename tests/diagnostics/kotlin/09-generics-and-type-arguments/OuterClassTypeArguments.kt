//! verdict: kotlinc 2.4.20 reject h=03f258647dc534ff TYPE_ARGUMENTS_FOR_OUTER_CLASS_WHEN_NESTED_REFERENCED@15:28 WRONG_NUMBER_OF_TYPE_ARGUMENTS@16:24
open class Outer<T>(val value: T) {
    open inner class Inner {
        fun outerValue(): T = value
    }

    inner class Pair<U>(val other: U)

    class Nested<X>
}

fun inner(inner: Outer<Int>.Inner): Int = inner.outerValue()
fun pair(pair: Outer<Int>.Pair<String>): String = pair.other
fun nested(nested: Outer.Nested<String>) {}
fun redundant(nested: Outer<Int>.Nested<String>) {} //~ K09003 nested-class-has-no-outer
fun tooMany(pair: Outer<Int, Int>.Pair<String>) {} //~ K09002 outer-arity

class Strings : Outer<String>("") {
    inner class Text : Outer<String>.Inner()
}
