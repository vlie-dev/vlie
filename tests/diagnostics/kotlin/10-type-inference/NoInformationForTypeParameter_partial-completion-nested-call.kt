//! tests: K10003 partial-completion-nested-call
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a181362a7f5fd706
//! tests: K11003 nested-partial-call-match
// Under K2 partial completion, nested generic calls whose return-type
// variable sits in an invariant position or carries only an integer literal
// bound stay open for the enclosing call's overload selection and inference.
class Box<T>(var value: T)

fun <T> boxOf(x: T): Box<T> = Box(x)
fun <T> id(x: T): T = x

@JvmName("acceptBoxAny")
fun acceptBox(b: Box<Any>) {}
@JvmName("acceptBoxInt")
fun acceptBox(b: Box<Int>) {}

fun acceptNum(x: Long) {}
fun acceptNum(x: String) {}

fun <U> same(a: U, b: Box<U>): U = a

fun test() {
    acceptBox(boxOf("hi"))
    acceptNum(id(1))
    val merged: Any = same(1, boxOf("hi"))
}
