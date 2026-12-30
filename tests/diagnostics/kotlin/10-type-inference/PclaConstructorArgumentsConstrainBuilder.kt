//! tests: K10003 pcla-constructor-argument
//! tests: K06004 pcla-constructor-resolves-receiver
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=2e7cb315b37a7dd5
interface Input<T>
class Builder<T> : Input<T>
fun <T> construct(block: Builder<T>.() -> Unit): T = TODO()
class Primary(input: Input<String>)
class Secondary {
    constructor(input: Input<String>)
}
fun acceptInput(input: Input<String>) {}
fun primary(): Int {
    val result = construct { Primary(this) }
    return result.length
}
fun secondary(): Int {
    val result = construct { Secondary(input = this) }
    return result.length
}
fun ordinary(): Int {
    val result = construct { acceptInput(this) }
    return result.length
}
fun callable(accept: (Input<String>) -> Unit): Int {
    val result = construct { accept(this) }
    return result.length
}
class Generic<U>(input: Input<String>, val data: U)
fun generic(): Int {
    val result = construct { Generic(this, 1) }
    return result.length
}
open class Parent(input: Input<String>)
fun delegatedPrimary(): Int {
    val result = construct {
        class Local : Parent(this@construct)
    }
    return result.length
}
fun delegatedSecondary(): Int {
    val result = construct {
        class Local : Parent {
            constructor() : super(this@construct)
        }
    }
    return result.length
}
fun explicitGeneric(): Int {
    val result = construct { Generic<Int>(this, 1) }
    return result.length
}

class GenericInput<U>(input: Input<U>, val data: U)
fun <U> acceptGeneric(input: Input<U>) {}
fun explicitGenericInput(): Int {
    val result = construct { GenericInput<String>(this, "value") }
    return result.length
}
fun explicitGenericFunction(): Int {
    val result = construct { acceptGeneric<String>(this) }
    return result.length
}
