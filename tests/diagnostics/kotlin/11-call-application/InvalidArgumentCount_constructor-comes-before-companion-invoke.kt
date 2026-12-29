//! tests: K11002 constructor-comes-before-companion-invoke
//! verdict: kotlinc 2.4.20 reject h=7a3a74ccc069c6af CREATING_AN_INSTANCE_OF_ABSTRACT_CLASS@12:18 NONE_APPLICABLE@14:16 INTERFACE_AS_FUNCTION@15:19 UNRESOLVED_REFERENCE@16:16
abstract class Abstract {
    companion object {
        operator fun invoke() = "s"
        operator fun invoke(x: Int) = "s"
    }
}
sealed class Sealed { companion object { operator fun invoke() = "s" } }
interface Shape { companion object }
object Single
val ofAbstract = Abstract() //~ K14031
val ofSealed: String = Sealed()
val noneFits = Sealed("x") //~ K14032
val ofInterface = Shape() //~ K14035
val ofObject = Single() //~ K14035
