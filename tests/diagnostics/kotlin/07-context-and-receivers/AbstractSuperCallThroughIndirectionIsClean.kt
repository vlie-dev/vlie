//! expect: none
abstract class A {
    abstract fun f()
}

abstract class Mid : A()

class B : Mid() {
    override fun f() {
        super.f()
    }
}
