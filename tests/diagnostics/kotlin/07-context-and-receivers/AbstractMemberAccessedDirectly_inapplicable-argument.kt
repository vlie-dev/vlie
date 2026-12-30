//! tests: K11003 explicit-receiver
//! verdict: kotlinc 2.4.20 reject h=7b0791099edcf7c4 ABSTRACT_SUPER_CALL@6:39 ARGUMENT_TYPE_MISMATCH@6:44
//! tests: K07005 inapplicable-argument
abstract class A { abstract fun take(n: Int) }
class B : A() {
    override fun take(n: Int) { super.take("x") }
    //~^ K07005
    //~^^ K11003
}
