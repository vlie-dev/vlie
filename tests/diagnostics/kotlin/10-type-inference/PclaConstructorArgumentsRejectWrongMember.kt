//! tests: K06004 pcla-constructor-inferred-receiver
//! verdict: kotlinc 2.5.0 reject h=d27ac5aa2c1ed602 UNRESOLVED_REFERENCE@10:19
interface Input<T>
class Builder<T> : Input<T>
fun <T> construct(block: Builder<T>.() -> Unit): T = TODO()
class Primary(input: Input<Int>)

fun wrongMember(): Int {
    val result = construct { Primary(this) }
    return result.length //~ K06004
}
