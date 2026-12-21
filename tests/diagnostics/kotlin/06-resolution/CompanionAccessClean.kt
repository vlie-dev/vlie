//! expect: none
class Foo {
    companion object {
        val N = 1
    }
}

fun f() {
    val n = Foo.N
}
