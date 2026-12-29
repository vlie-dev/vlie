//! verdict: kotlinc 2.4.20 reject h=3729874df5fb370b UNRESOLVED_REFERENCE@12:32
open class Parent {
    class Inherited
}

private val instance = object : Parent() {
    fun own(value: Own): Own = value
    inner class Own
    fun inherited(value: Inherited): Inherited = value
}

private val invalid = object : HeaderOnly { //~ K06001
    inner class HeaderOnly
}
