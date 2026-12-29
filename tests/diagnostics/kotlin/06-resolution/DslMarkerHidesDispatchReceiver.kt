//! verdict: kotlinc 2.4.20 reject h=96639b7b286f028d DSL_SCOPE_VIOLATION@31:20 DSL_SCOPE_VIOLATION@33:16 DSL_SCOPE_VIOLATION@42:16 DSL_SCOPE_VIOLATION@51:13
// A member extension that only a hidden outer scope can dispatch is out of
// reach, for a bare call and for one on a written receiver.
@DslMarker
annotation class Html

@Html
interface Scope<T> {
    fun List<T>.pick(): T

    fun String.put(value: T): T
}

@Html
class Tag

@Html
class Table {
    fun String.cell() {}
}

fun <T> scope(scope: Scope<T>, build: Scope<T>.() -> Unit) = scope.build()

fun table(build: Table.() -> Unit) = Table().build()

fun tag(build: Tag.() -> Unit) = Tag().build()

fun written(texts: Scope<String>, numbers: Scope<Int>, values: List<String>) {
    scope(texts) {
        scope(numbers) {
            values.pick()
         // ^^^^^^^^^^^^^ K06004
            "".put("")
         // ^^^^^^^^^^ K06004
            "".put(1)
        }
    }
    scope(numbers) { scope(texts) { values.pick() } }
    table {
        "".cell()
        tag {
            "".cell()
         // ^^^^^^^^^ K06004
        }
    }
}

fun List<String>.bare(texts: Scope<String>, numbers: Scope<Int>) {
    scope(texts) {
        scope(numbers) {
            pick()
         // ^^^^^^ K06004
        }
    }
    scope(numbers) { scope(texts) { pick() } }
}
