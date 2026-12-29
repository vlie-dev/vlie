//! tests: K07003 more-specific-interface
//! verdict: kotlinc 2.4.20 accept h=699e21607a3b6842
//! expect: none
interface Contract { val size: Int; fun value(): Any }
interface Mid : Contract
interface Default : Contract { override val size: Int get() = 1; override fun value(): String = "v" }
class Derived : Mid, Default {
    override val size: Int get() = super.size
    override fun value(): String { val s: String = super.value(); return s }
}
