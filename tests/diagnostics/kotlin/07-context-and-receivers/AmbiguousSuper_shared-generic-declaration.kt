//! tests: K07003 shared-generic-declaration
//! verdict: kotlinc 2.4.20 accept h=6cf7adc2b4d378e5
//! expect: none
interface Action<R> { fun result(value: String): R }
abstract class Base<A> : Action<A?> {
    override fun result(value: String): A? = null
}
interface Derived<R> : Action<R>
class Child : Base<Array<Int>>(), Derived<Array<Int>?> {
    override fun result(value: String) = super.result(value.trim())
}
open class Parent : Action<String> { override fun result(value: String) = value }
class Sibling : Parent(), Derived<String> {
    override fun result(value: String) = super.result(value)
}
