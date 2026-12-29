//! tests: K07003 diamond-reabstracted-other-concrete
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=5156da3de0da833c
// When a diamond supertype re-abstracts a member on one branch (`J : I`),
// override resolution classifies that supertype (`M`) as abstract, so the
// remaining concrete supertype (`O`) wins without ambiguity.
interface I { fun f() {} }
interface J : I { abstract override fun f() }
interface K : I
abstract class M : J, K
interface O { fun f() {} }
class C : M(), O {
    override fun f() { super.f() }
}
