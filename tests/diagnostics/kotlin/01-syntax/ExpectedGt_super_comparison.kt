//! expect: none
//! tests: K01008 super-comparison
//! verdict: kotlinc 2.4.20 accept h=3332dd51f5486044
open class B : Comparable<Int> {
    override fun compareTo(other: Int) = 0
    operator fun plus(other: Int) = 0
    operator fun get(index: Int) = 0
    operator fun contains(element: Int) = true
    operator fun unaryMinus() = 0
}
class A : B() {
    fun less() = super<1
    fun sum() = super + 1
    fun element() = super[0]
    fun member() = 1 in super
    fun negated() = -super
    fun grouped() = (super) + 1
}
