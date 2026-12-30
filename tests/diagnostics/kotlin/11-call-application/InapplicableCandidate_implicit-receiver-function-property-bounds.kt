//! tests: K11003 implicit-receiver-function-property-bounds
//! verdict: kotlinc 2.4.21 accept h=bca3f2cb157e064c
//! language-version: 2.0
//! expect: none
class Top

class Near

class Missing

typealias MaybeNames = List<String>?

class Holder {
    val names: List<String>.(Int) -> Near = { Near() }
    val mutable: MutableList<String>.(Int) -> Near = { Near() }
    val aliased: MaybeNames.(Int) -> Near = { Near() }
    val exact: String.(Int) -> Near = { Near() }
    val anything: Any.(Int) -> Near = { Near() }
}

fun List<Int>.names(n: Int): Top = Top()

fun <E> MutableList<E>.mutable(n: Int): Top = Top()

fun String?.exact(n: Int): Top = Top()

fun <E> E.anything(n: Int): Top = Top()

fun <T : List<Int>> boundedReceiver(holder: Holder, x: T) {
    with(holder) { val r: Top = x.names(1) }
}

fun <E> rigidArgument(holder: Holder, x: MutableList<E>) {
    with(holder) { val r: Top = x.mutable(1) }
}

fun aliasTakesNonNull(holder: Holder, x: List<String>) {
    with(holder) { val r: Near = x.aliased(1) }
}

fun <T : String?> nullableBound(holder: Holder, x: T) {
    with(holder) { val r: Top = x.exact(1) }
}

fun <T> unbounded(holder: Holder, x: T) {
    with(holder) { val r: Top = x.anything(1) }
}

class Dsl {
    val String.dispatched: ((Int) -> Int) -> Near
        get() = { Near() }
    val String.foreign: Missing.((Int) -> Int) -> Near
        get() = { Near() }
    val String.strict: ((Int) -> Int) -> Near
        get() = { Near() }
}

fun String.dispatched(step: (String) -> Int): Top = Top()

fun String.foreign(step: (String) -> Int): Top = Top()

fun String?.strict(step: (String) -> Int): Top = Top()

fun nullableDispatch(dsl: Dsl?) {
    with(dsl) { val r: Top = "x".dispatched { it.length } }
}

fun foreignValueReceiver(dsl: Dsl) {
    with(dsl) { val r: Top = "x".foreign { it.length } }
}

fun nullableWrittenReceiver(dsl: Dsl, text: String?) {
    with(dsl) { val r: Top = text.strict { it.length } }
}

val String.valued: ((Int) -> Int) -> Near
    get() = { Near() }

fun topLevelValueCallee() {
    val valued: String.((String) -> Int) -> Top = { Top() }
    val r: Top = "x".valued { it.length }
}
