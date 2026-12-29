//! tests: K14007 concrete-overload
//! expect: none
interface A { fun run(x: Int) }

fun interface B : A {
    fun run(x: String) {}
}
