//! verdict: kotlinc 2.4.20 accept h=7dc0f33c5ffaba5d
//! tests: K04002 accessible-callable-constructor
//! expect: none
class Mixed private constructor(val x: Int) {
    constructor(text: String) : this(text.length)
    fun reference(): (Int) -> Mixed = ::Mixed
}
open class Base protected constructor()
class Derived : Base() {
    fun reference(): () -> Base = ::Base
}
fun reference(): (String) -> Mixed = ::Mixed
