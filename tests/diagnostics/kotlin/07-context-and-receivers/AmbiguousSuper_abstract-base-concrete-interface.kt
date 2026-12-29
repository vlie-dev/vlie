//! tests: K07003 abstract-base-concrete-interface
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a4b9592e183b8ce2
// Sibling case: an abstract superclass inheriting an abstract interface member
// alongside a direct interface that supplies a concrete default override.
interface Contract { fun value(): String }
abstract class AbstractBase : Contract
interface ConcreteDefault : Contract { override fun value(): String = "value" }
class Derived : AbstractBase(), ConcreteDefault {
    override fun value(): String = super.value()
}
