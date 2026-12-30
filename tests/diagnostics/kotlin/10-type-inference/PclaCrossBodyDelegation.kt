//! tests: K10003 pcla-cross-body-delegation
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=538ba07ff5f94fba
interface Input<T>
class Builder<T> : Input<T>
fun <T> build(block: Builder<T>.() -> Unit): T = TODO()
open class Parent(input: Input<String>)
fun <T> identity(value: T): T = value
fun acceptsString(input: Input<String>) {}
fun nestedGeneric(): Int {
    val result = build {
        val captured = this
        class Local : Parent(identity(captured))
    }
    return result.length
}
fun nestedMember(): Int {
    val result = build {
        class Local {
            fun inner() { acceptsString(this@build) }
        }
    }
    return result.length
}
fun doubleNested(): Int {
    val result = build {
        class Local {
            fun inner() { class Nested : Parent(this@build) }
        }
    }
    return result.length
}
