//! verdict: kotlinc 2.4.20 accept h=b136cd47ded47aa9
//! tests: K06009 kinds-are-values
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
