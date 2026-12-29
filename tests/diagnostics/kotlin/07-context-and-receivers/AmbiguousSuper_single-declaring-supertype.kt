//! verdict: kotlinc 2.4.20 accept h=7d35477fa1dd4d47
//! tests: K07003 single-declaring-supertype
//! expect: none
interface A { fun f() {} }
interface B { fun h() {} }
class C : A, B {
    val g = super.f()
}
