interface A { fun f() {} }
interface B { fun f() {} }
class C : A, B {
    override fun f() { super.f() }
                          // ^ K07003
}
