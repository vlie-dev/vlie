//! tests: K07003 any-member-arity
//! verdict: kotlinc 2.4.20 accept h=39649b7282b3d4f6
//! expect: none
interface I { override fun toString(): String }
interface J
class C : I, J {
    override fun toString(): String = super.toString()
    override fun hashCode(): Int = super.hashCode()
}
open class K
class D : K(), J { override fun toString(): String = super.toString() }
class E : I {
    override fun toString(): String = super.toString()
}
