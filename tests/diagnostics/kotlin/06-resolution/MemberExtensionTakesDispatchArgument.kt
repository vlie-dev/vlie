// A member extension of a generic class names the class's type parameter,
// which the dispatch receiver gives an argument.
interface Scope<T> {
    fun List<T>.pick(): T

    fun T.wrap(): List<T>

    infix fun <R> List<T>.pairedWith(other: R): Pair<T, R>
}

interface TextScope : Scope<String>

fun number(scope: Scope<Int>, values: List<Int>): Int = with(scope) { values.pick() }

fun inherited(scope: TextScope, values: List<String>): Int = with(scope) {
    values.pick().length + "".wrap().pick().length + (values pairedWith 1).first.length
}

fun <E> generic(scope: Scope<E>, values: List<E>): E = with(scope) { values.pick() }

fun innermost(outer: Scope<Int>, inner: Scope<String>, values: List<String>): Int =
    with(outer) { with(inner) { values.pick().length } }

fun List<String>.implicit(scope: Scope<String>): Int = with(scope) { pick().length }

fun otherArgument(scope: Scope<Int>, values: List<String>) {
    with(scope) { values.pick() }
 //               ^^^^^^^^^^^^^ K06011
}
