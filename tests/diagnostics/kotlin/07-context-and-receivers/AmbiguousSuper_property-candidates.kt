//! tests: K07003 property-candidates
//! verdict: kotlinc 2.4.20 reject h=2f1a54a31914ca8b AMBIGUOUS_SUPER@6:33
interface A { val p: Int get() = 1 }
interface B { val p: Int get() = 2 }
class C : A, B {
    override val p: Int get() = super.p
//                                    ^ K07003
}
