//! verdict: kotlinc 2.4.20 accept h=bf858e5a3663c153
//! tests: K06011 subtype-receiver-extension
//! expect: none
open class Base
class Derived : Base()

val Base.tag: Int get() = 0

fun f(d: Derived): Int = d.tag
