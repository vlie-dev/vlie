//! tests: K07003 delegation-and-override
//! verdict: kotlinc 2.4.20 reject h=671e2378a8a77c67 AMBIGUOUS_SUPER@7:36
interface Contract { fun value(): String }
open class Base(c: Contract) : Contract by c
interface Other : Contract { override fun value(): String = "o" }
class Derived(c: Contract) : Base(c), Other {
    override fun value(): String = super.value()
//                                       ^ K07003
}
