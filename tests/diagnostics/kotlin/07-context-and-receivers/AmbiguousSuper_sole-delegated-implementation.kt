//! tests: K07005 delegated-implementation
//! tests: K07003 sole-delegated-implementation
//! verdict: kotlinc 2.4.20 accept h=8bffa4da9fab8172
//! expect: none
// Delegating `Contract` implements it in `Base`, its only implementation.
interface Contract { fun value(): String }
open class Base(c: Contract) : Contract by c
interface Other : Contract
class Derived(c: Contract) : Base(c), Other {
    override fun value(): String = super.value()
}
