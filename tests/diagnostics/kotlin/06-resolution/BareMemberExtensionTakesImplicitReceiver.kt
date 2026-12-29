//! verdict: kotlinc 2.4.20 reject h=45d6bc97a37c6d62 UNRESOLVED_REFERENCE_WRONG_RECEIVER@37:19
// A bare call reaches a member extension of a function literal's receiver
// through another implicit receiver, and its callbacks take their inputs from
// that function.
interface Scope<T> {
    fun List<T>.pick(): T

    fun List<T>.pick(index: (T) -> Int): Int

    fun List<T>.each(action: (T) -> Unit)

    fun List<T>.total(): T
}

class Unrelated

fun Unrelated.pick(): Unrelated = this

fun each(count: Int) {}

fun List<String>.callback(scope: Scope<String>): Int = with(scope) { pick { it.length } }

fun List<String>.reference(scope: Scope<String>): Int = with(scope) { pick(String::length) }

fun List<String>.competing(scope: Scope<String>): Int = with(scope) {
    each { println(it.length) }
    pick().length
}

fun List<String>.outer(scope: Scope<String>, other: Scope<Int>): Int = with(scope) {
    with(other) { pick { it.length } + pick().length }
}

fun List<String>.topLevel(scope: Scope<String>) = with(scope) { each(1) }

fun List<Double>.otherArgument(scope: Scope<String>) {
    with(scope) { total() }
 //               ^^^^^ K06011
}
