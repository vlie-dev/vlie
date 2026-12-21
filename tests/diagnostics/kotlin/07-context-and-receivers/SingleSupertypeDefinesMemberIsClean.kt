//! expect: none
interface A { fun f() {} }
interface B { fun h() {} }
class C : A, B {
    val g = super.f()
}
