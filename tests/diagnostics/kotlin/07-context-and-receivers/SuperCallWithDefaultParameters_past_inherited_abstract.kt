//! tests: K13012 past-inherited-abstract
//! verdict: kotlinc 2.4.20 reject h=1bdcc3789615e55c SUPER_CALL_WITH_DEFAULT_PARAMETERS@8:48
//! tests: K07003 default-past-inherited-abstract
interface Contract { fun value(x: Int = 1): String }
abstract class Base : Contract
interface Default : Contract { override fun value(x: Int): String = "v" }
class Derived : Base(), Default {
    override fun value(x: Int): String = super.value()
//                                             ^ K13012
}
