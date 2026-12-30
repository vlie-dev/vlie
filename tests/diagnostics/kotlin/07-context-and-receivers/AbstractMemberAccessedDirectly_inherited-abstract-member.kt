//! verdict: kotlinc 2.4.20 reject h=90323c5d3f13fe74 ABSTRACT_SUPER_CALL@11:15
//! tests: K07005 inherited-abstract-member
abstract class A {
    abstract fun f()
}

abstract class Mid : A()

class B : Mid() {
    override fun f() {
        super.f() //~ K07005
    }
}
