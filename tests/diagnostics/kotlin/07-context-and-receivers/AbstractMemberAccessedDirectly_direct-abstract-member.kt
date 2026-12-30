//! verdict: kotlinc 2.5.0 reject h=f05918d1f1901551 ABSTRACT_SUPER_CALL@9:15
//! tests: K07005 direct-abstract-member
abstract class A {
    abstract fun f()
}

class B : A() {
    override fun f() {
        super.f()
     // ^^^^^^^^^ K07005
    }
}
