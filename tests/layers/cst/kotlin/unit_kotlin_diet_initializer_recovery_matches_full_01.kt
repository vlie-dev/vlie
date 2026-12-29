//! cst: both
fun foo(x: Any?) {
    x ?:
    val foo = 1
}
class A {
    val z = null ?:
    val x = 4
    val y = null ?:
    fun baz() = 5
    val q = null ?:
    fun String.() = 6
}
