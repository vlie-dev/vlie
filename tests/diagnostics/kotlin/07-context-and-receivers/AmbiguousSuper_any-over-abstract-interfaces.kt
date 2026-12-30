//! tests: K07003 any-over-abstract-interfaces
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a9e5a28726776c72
// Methods of `Any` (`toString`, `hashCode`, `equals`) ignore abstract
// interface redeclarations and fall back to `Any`.
interface A {
    override fun toString(): String
    override fun hashCode(): Int
    override fun equals(other: Any?): Boolean
}
interface B {
    override fun toString(): String
    override fun hashCode(): Int
    override fun equals(other: Any?): Boolean
}
class C : A, B {
    override fun toString(): String = super.toString()
    override fun hashCode(): Int = super.hashCode()
    override fun equals(other: Any?): Boolean = super.equals(other)
}
