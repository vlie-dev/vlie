interface Input<T>
class Builder<T> : Input<T>
fun <T> construct(block: Builder<T>.() -> Unit): T = TODO()
class Primary(input: Input<String>)

fun use(accept: (Input<Int>) -> Unit) {
    val constructed = construct { Primary(this) }
    val called = construct { accept(this) }
}
