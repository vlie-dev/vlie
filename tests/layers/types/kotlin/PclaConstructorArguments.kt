interface Input<T>
class Builder<T> : Input<T>
fun <T> construct(block: Builder<T>.() -> Unit): T = TODO()
class Primary(input: Input<String>)
class Generic<U>(input: Input<U>, data: U)
fun <U> acceptGeneric(input: Input<U>) {}

fun use(accept: (Input<Int>) -> Unit) {
    val constructed = construct { Primary(this) }
    val called = construct { accept(this) }
    val explicitConstructor = construct { Generic<String>(this, "text") }
    val explicitFunction = construct { acceptGeneric<Int>(this) }
}
