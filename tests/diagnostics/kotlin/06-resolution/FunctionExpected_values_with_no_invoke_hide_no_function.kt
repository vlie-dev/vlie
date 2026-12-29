//! verdict: kotlinc 2.4.20 reject h=af2b9a0d524eea9b UNRESOLVED_REFERENCE@22:5
//! tests: K06007 recovery-after-non-callable
//! tests: K06007 values-with-no-invoke-hide-no-function
// `f()` means a function farther out when the nearer `f` is a value that has
// no `invoke`.
fun f(): String = ""
class A {
    val f: Int = 1
    fun member(): String = f()
}
class B {
    val v: Int = 1
    fun v(): String = ""
    fun both(): String = v()
}
fun parameter(f: Int): String = f()
fun local(): String {
    val f = 1
    return f()
}
fun only(g: Int) {
    g()
 // ^^^ K06007
}
// A value of an extension-function type is the callee before the receiver's
// own property of the name, which has no `invoke`.
class Extending {
    val length: String.() -> Int = { 1 }
    fun member(): Int = "".length()
}
fun parameter(length: String.() -> Int): Int = "".length()
fun captured(length: String.() -> Int): () -> Int = { "".length() }
fun localValue(): Int {
    val length: String.() -> Int = { 1 }
    return "".length()
}
