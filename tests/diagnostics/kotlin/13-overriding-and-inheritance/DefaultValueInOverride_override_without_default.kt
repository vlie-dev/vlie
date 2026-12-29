//! tests: K13011 override-without-default
//! expect: none
open class A {
    open fun f(x: Int) {}
}

class B : A() {
    override fun f(x: Int) {}
}
