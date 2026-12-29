//! tests: K09002 outer-class-type-arguments
//! tests: K09003 outer-class-type-arguments
//! verdict: kotlinc 2.4.20 reject h=fb9b1691675fd56a TYPE_ARGUMENTS_FOR_OUTER_CLASS_WHEN_NESTED_REFERENCED@17:28 WRONG_NUMBER_OF_TYPE_ARGUMENTS@18:24 TYPE_ARGUMENTS_FOR_OUTER_CLASS_WHEN_NESTED_REFERENCED@24:10 WRONG_NUMBER_OF_TYPE_ARGUMENTS@25:10 TYPE_ARGUMENTS_FOR_OUTER_CLASS_WHEN_NESTED_REFERENCED@26:10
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

fun Outer<Int>.Nested<String>.redundantReceiver() {} //~ K09003 nested-class-has-no-outer
fun Outer<Int, Int>.Pair<String>.tooManyReceiver() {} //~ K09002 outer-arity
val Outer<Int>.Nested<String>.redundantProperty: Int get() = 1 //~ K09003 nested-class-has-no-outer
