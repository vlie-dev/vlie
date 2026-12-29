//! tests: K07003 redeclared-abstract-candidate
//! verdict: kotlinc 2.4.20 accept h=fd8a1c36115f792d
//! expect: none
interface Contract { fun value(): Any }
abstract class Base : Contract { abstract override fun value(): Any }
interface Default : Contract { override fun value(): String = "v" }
class Derived : Base(), Default {
    override fun value(): String { val s: String = super.value(); return s }
}
