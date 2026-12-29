//! tests: K07003 abstract-candidates
//! verdict: kotlinc 2.4.20 reject h=1574eb722ba56c73 AMBIGUOUS_SUPER@6:24
interface A { fun f() }
interface B { fun f() }
class C : A, B {
    override fun f() { super.f() }
//                           ^ K07003
}
