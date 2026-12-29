//! verdict: kotlinc 2.4.20 reject h=196df8ef98a6b673 CANNOT_INFER_PARAMETER_TYPE@40:5
//! tests: K10003 builder-call-names-no-variable
// Every call in a builder lambda is a constraint on the builder's type
// variable: a generic member's argument, a member extension's receiver and
// an extension of the builder itself. A call that names no type argument of
// the builder is none.
interface Sink<T : Any> {
    fun <R> accept(value: T, tag: R)

    fun List<T>.flush()

    infix fun <R> Set<T>.tagged(tag: R)

    fun close()
}

class Drain<T : Any> {
    fun first(): T = TODO()
}

fun <T : Any> drain(block: Sink<T>.() -> Unit): Drain<T> = TODO()

fun <T : Any> Sink<T>.send(value: T) {}

fun Sink<String>.sendText() {}

fun genericMember(): Int = drain { accept("", 1) }.first().length

fun memberExtension(): Int = drain { listOf("").flush() }.first().length

fun genericMemberExtension(): Int = drain { setOf("") tagged 1 }.first().length

fun builderExtension(): Int = drain { send("") }.first().length

fun nonGenericBuilderExtension(): Int = drain { sendText() }.first().length

fun explicitReceiver(): Int = drain { this.send("") }.first().length

fun uninformed() {
    drain { close() }.first()
 // ^^^^^^^^^^^^^^^ K10003
}
