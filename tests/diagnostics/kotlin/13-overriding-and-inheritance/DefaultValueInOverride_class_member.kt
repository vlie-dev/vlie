//! tests: K13011 class-member
open class A {
    open fun f(x: Int) {}
}

class B : A() {
    override fun f(x: Int = 5) {}
                // ^^^^^^^^^^ K13011
}
