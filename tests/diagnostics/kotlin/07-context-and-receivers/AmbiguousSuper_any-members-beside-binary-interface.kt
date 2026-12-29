//! tests: K07003 any-members-beside-binary-interface
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=71f7d271c49103c5
// `super` names the one superclass's `Any` members beside any interface.
interface First
interface Second
class C : First, Second {
    override fun equals(other: Any?): Boolean = super.equals(other)
    override fun hashCode(): Int = super.hashCode()
    override fun toString(): String = super.toString()
}
abstract class Base
abstract class Derived : Base(), AutoCloseable {
    override fun toString() = super.toString()
}
