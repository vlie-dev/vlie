//! tests: K11003 implicit-receiver-function-property-fallback
//! verdict: kotlinc 2.4.21 accept h=07af066c89b2d774
//! language-version: 2.0
//! expect: none
class Top

class Near

class Holder {
    val generic: List<String>.(Int) -> Near = { Near() }
    val matching: List<Int>.(Int) -> Near = { Near() }
    private val hidden: String.(Int) -> Near = { Near() }
    val exact: String.(Int) -> Near = { Near() }
    val typed: String.(Int, (Int) -> Int) -> Near = { _, _ -> Near() }
    val arity: String.((Int) -> Int) -> Near = { Near() }
}

class Dsl {
    val String.scoped: ((Int) -> Int) -> Top
        get() = { Top() }
}

class Outer {
    val scoped: String.((String) -> Int) -> Near = { Near() }
}

fun List<Int>.generic(n: Int): Top = Top()

fun List<Int>.matching(n: Int): Top = Top()

fun String.hidden(n: Int): Top = Top()

fun String?.exact(n: Int): Top = Top()

fun String.typed(seed: String, step: (String) -> Int): Top = Top()

fun String.arity(step: (Int, Int) -> Int): Top = Top()

fun genericReceiver(holder: Holder, numbers: List<Int>) {
    with(holder) { val r: Top = numbers.generic(1) }
    with(holder) { val r: Near = numbers.matching(1) }
}

fun genericLocalValue(numbers: List<Int>) {
    val generic: List<String>.(Int) -> Near = { Near() }
    val r: Top = numbers.generic(1)
}

fun hiddenProperty(holder: Holder) {
    with(holder) { val r: Top = "x".hidden(1) }
}

fun nullableReceiver(holder: Holder, text: String?) {
    with(holder) { val r: Top = text.exact(1) }
}

fun argumentType(holder: Holder) {
    with(holder) { val r: Top = "x".typed("seed") { it.length } }
    with(holder) { val r: Near = "x".typed(1) { it + 1 } }
}

fun callbackArity(holder: Holder) {
    with(holder) { val r: Top = "x".arity { a, b -> a + b } }
    with(holder) { val r: Near = "x".arity { it + 1 } }
}

fun nearerExtensionProperty(outer: Outer, dsl: Dsl) {
    with(outer) { with(dsl) { val r: Top = "x".scoped { it + 1 } } }
}
