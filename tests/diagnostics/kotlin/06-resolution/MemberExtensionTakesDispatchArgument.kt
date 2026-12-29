//! verdict: kotlinc 2.4.20 reject h=b11de9fe800b38bf UNRESOLVED_REFERENCE_WRONG_RECEIVER@45:40 UNRESOLVED_REFERENCE_WRONG_RECEIVER@52:26
// A member extension of a generic class names the class's type parameter,
// which the dispatch receiver gives an argument.
interface Scope<T> {
    fun List<T>.pick(): T

    fun T.wrap(): List<T>

    infix fun <R> List<T>.pairedWith(other: R): Pair<T, R>

    fun String.put(value: T): T

    operator fun List<T>.unaryMinus(): T

    operator fun List<T>.invoke(index: Int): T
}

interface TextScope : Scope<String>

fun number(scope: Scope<Int>, values: List<Int>): Int = with(scope) { values.pick() }

fun inherited(scope: TextScope, values: List<String>): Int = with(scope) {
    values.pick().length + "".wrap().pick().length + (values pairedWith 1).first.length
}

fun <E> generic(scope: Scope<E>, values: List<E>): E = with(scope) { values.pick() }

fun innermost(outer: Scope<Int>, inner: Scope<String>, values: List<String>): Int =
    with(outer) { with(inner) { values.pick().length } }

// The inner scope's `pick` takes no `List<String>`, and the outer one's does.
fun outermost(outer: Scope<String>, inner: Scope<Int>, values: List<String>): Int =
    with(outer) {
        with(inner) {
            val named = values.pick().length + "".put("a").length
            named + (values pairedWith 1).first.length + (-values).length + values(0).length
        }
    }

class Dispatcher : Scope<String> by TODO() {
    fun byClass(inner: Scope<Int>, values: List<String>): Int = with(inner) { values.pick().length }
}

fun neither(outer: Scope<String>, inner: Scope<Int>, values: List<Double>) {
    with(outer) { with(inner) { values.pick() } }
 //                             ^^^^^^^^^^^^^ K06011
}

fun List<String>.implicit(scope: Scope<String>): Int = with(scope) { pick().length }

fun otherArgument(scope: Scope<Int>, values: List<String>) {
    with(scope) { values.pick() }
 //               ^^^^^^^^^^^^^ K06011
}
