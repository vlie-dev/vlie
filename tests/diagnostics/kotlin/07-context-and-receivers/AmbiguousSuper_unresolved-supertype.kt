//! verdict: kotlinc 2.5.0 reject h=67baabd00242fa2c UNRESOLVED_REFERENCE@4:28
//! tests: K07003 unresolved-supertype
open class Present { open fun run() {} }
class Derived : Present(), Missing {
//                         ^^^^^^^ K06001
    override fun run() { super.run() }
}
