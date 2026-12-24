//! verdict: kotlinc 2.4.20 reject h=fd62051c7c696932 OPERATOR_MODIFIER_REQUIRED@20:7 OPERATOR_MODIFIER_REQUIRED@21:6 OPERATOR_MODIFIER_REQUIRED@22:7 OPERATOR_MODIFIER_REQUIRED@23:7 OPERATOR_MODIFIER_REQUIRED@24:5 OPERATOR_MODIFIER_REQUIRED@25:5 OPERATOR_MODIFIER_REQUIRED@26:5 OPERATOR_MODIFIER_REQUIRED@27:6 OPERATOR_MODIFIER_REQUIRED@28:5 OPERATOR_MODIFIER_REQUIRED@29:7
// A function named like a convention is no operator without the modifier. An
// override is one when the function it overrides is.
class V {
    fun plus(o: V): V = this
    fun rangeTo(o: V): V = this
    fun contains(o: V): Boolean = true
    fun compareTo(o: V): Int = 0
    fun get(i: Int): V = this
    fun set(i: Int, v: V) {}
    fun unaryMinus(): V = this
    fun inc(): V = this
    fun timesAssign(o: V) {}
}
class E
fun E.minus(o: E): E = this

fun ordinary(a: V, b: V, e: E) {
    var v = a
    a + b //~ K18005 plus
    a..b //~ K18005 range-to
    a in b //~ K18005 contains
    a < b //~ K18005 compare-to
    a[1] //~ K18005 get
    a[1] = b //~ K18005 set
    -a //~ K18005 unary-minus
    v++ //~ K18005 inc
    a *= b //~ K18005 times-assign
    e - e //~ K18005 extension
    a.plus(b)
}

interface Adds { operator fun plus(o: Int): Int }
class Inherits : Adds { override fun plus(o: Int): Int = o }
open class Base { operator fun get(i: Int): Int = i }
class Derived : Base()

class Beside { fun plus(o: Int): Int = o }
operator fun Beside.plus(o: Int): String = ""

fun operators(i: Inherits, d: Derived, b: Beside) {
    i + 1
    d[1]
    val s: String = b + 1
}
