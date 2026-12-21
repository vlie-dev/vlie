//! expect: none
open class Base
class Derived : Base()

val Base.tag: Int get() = 0

fun f(d: Derived): Int = d.tag
