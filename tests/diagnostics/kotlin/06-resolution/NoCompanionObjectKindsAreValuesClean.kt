//! expect: none
object Single

fun any(a: Any) {}

fun f() {
    any(Single)
    any(Unit)
    val c = Foo()
    val r = Foo::m
}

class Foo {
    fun m() {}
}
