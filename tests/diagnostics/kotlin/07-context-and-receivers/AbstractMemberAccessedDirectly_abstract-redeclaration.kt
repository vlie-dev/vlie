//! tests: K07005 abstract-redeclaration
//! verdict: kotlinc 2.4.20 reject h=8b5fe44d8bbd042c ABSTRACT_SUPER_CALL@6:30
interface I { fun f() {} }
abstract class B : I { abstract override fun f() }
class C : B(), I {
    override fun f() { super.f() }
//                     ^^^^^^^^^ K07005
}
