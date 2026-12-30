//! tests: K07003 class-and-interface
//! verdict: kotlinc 2.4.20 reject h=b61c6e4165eb3fc5 AMBIGUOUS_SUPER@19:36
// `Base` and `Default` each override `value` concretely, so `super.value()`
// names neither.

interface Contract {
    fun value(): String
}

abstract class Base : Contract {
    override fun value(): String = "base"
}

interface Default : Contract {
    override fun value(): String = "value"
}

class Derived : Base(), Default {
    override fun value(): String = super.value()
                                      // ^ K07003
}
