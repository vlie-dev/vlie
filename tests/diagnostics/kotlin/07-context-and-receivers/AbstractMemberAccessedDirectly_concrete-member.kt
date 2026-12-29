//! verdict: kotlinc 2.4.20 accept h=e7beb9d75995db5b
//! tests: K07005 concrete-member
//! expect: none
open class A {
    open fun f() {}
}

class B : A() {
    override fun f() {
        super.f()
    }
}
