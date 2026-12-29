//! verdict: kotlinc 2.4.20 reject h=3491c888291ab957 UNRESOLVED_REFERENCE@4:23 ABSTRACT_SUPER_CALL@7:30
//! tests: K07005 unresolved-supertype
interface I { fun f() }
abstract class Base : Missing(), I { //~ K06001
}
class D : Base() {
    override fun f() { super.f() }
}
