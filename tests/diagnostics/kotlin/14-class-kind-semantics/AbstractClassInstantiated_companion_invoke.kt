//! tests: K14031 companion-invoke
//! expect: none
abstract class A {
    companion object {
        operator fun invoke(n: Int): Int = n
    }
}

fun make() {
    val x = A(1)
}
