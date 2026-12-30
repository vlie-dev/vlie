//! tests: K07003 inherited-abstract-candidate
//! verdict: kotlinc 2.4.20 accept h=413095a2a5ecc858
//! expect: none
// `Base` only inherits the abstract `Contract.value`, so `Default` holds the
// one concrete implementation and `super.value()` names it.

interface Contract {
    fun value(): String
}

abstract class Base : Contract

interface Default : Contract {
    override fun value(): String = "value"
}

class Derived : Base(), Default {
    override fun value(): String = super.value()
}
