//! tests: K14007 reabstracts-default
//! expect: none
interface A { fun run(x: Int) {} }

fun interface B : A {
    override fun run(x: Int)
}
