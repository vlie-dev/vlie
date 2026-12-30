//! verdict: kotlinc 2.5.0 reject h=b4b14a8d39280799 AMBIGUOUS_SUPER@6:24
//! tests: K07003 two-interfaces
interface A { fun f() {} }
interface B { fun f() {} }
class C : A, B {
    override fun f() { super.f() }
                          // ^ K07003
}
