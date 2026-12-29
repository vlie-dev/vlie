//! verdict: kotlinc 2.4.20 accept h=f7a7dc6b4f10fc78
//! tests: K06009 companion-access
//! expect: none
class Foo {
    companion object {
        val N = 1
    }
}

fun f() {
    val n = Foo.N
}
