//! tests: K07005 reabstracted-direct-supertype
//! verdict: kotlinc 2.4.20 reject h=289905349e624568 ABSTRACT_SUPER_CALL@9:30
// When a direct supertype (`J`) extends a concrete direct supertype (`I`) and
// re-abstracts the member, `I` is dropped and `super.f()` targets abstract `J`,
// reporting K07005 instead of K07003.
interface I { fun f() {} }
interface J : I { abstract override fun f() }
class C : I, J {
    override fun f() { super.f() }
                    // ^^^^^^^^^ K07005
}
