//! tests: K11001 property-not-invoked
//! verdict: kotlinc 2.4.21 reject h=e75af6e9fb2ba5d9 UNINITIALIZED_VARIABLE@13:13
//! language-version: 2.0
// A property of the callee's name whose type is inferred from the very call
// is not invoked, so reading it to rule it out makes nothing recursive.
class Holder
fun Int.f(): String = "extension"
class OwnProperty {
    val f = f()
    fun f() = 42.f()
}
class PropertyChain {
    val f = g
    //      ^ K21001 uninitialized-forward-read
    val g = h()
    fun h() = 42.f()
}
fun Int.q(): String = "extension"
class FunctionChain {
    val q = a()
    fun a() = b()
    fun b() = 42.q()
}
fun Int.w(): String = "extension"
class OuterReceiver {
    val w = make()
    fun make() = with(Holder()) { 42.w() }
}
fun OwnReceiver.e(): String = "extension"
class OwnReceiver {
    val e = make()
    fun make() = this.e()
}
fun OtherObject.x(): String = "extension"
class OtherObject {
    val x = make(OtherObject())
    fun make(other: OtherObject) = other.x()
}
fun top(): String = "top"
class BareCall {
    val top = make()
    fun make() = top()
}
fun Int.l(block: () -> Int): String = "extension"
class LambdaArgument {
    val l = make()
    fun make() = 42.l { 1 }
}
fun Int.p(): String = "extension"
class ExtensionProperty {
    val Int.p get() = make()
    fun make() = 42.p()
}
fun LambdaOwnReceiver.m(block: () -> Int): String = "extension"
class LambdaOwnReceiver {
    val m = make()
    fun make() = this.m { 1 }
}
