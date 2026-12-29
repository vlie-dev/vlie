//! verdict: kotlinc 2.4.20 accept h=9ddbb1a6bc2ef100
//! tests: K12003 super-plain-call
//! expect: none
open class Base {
    open fun greet() {}
}

class Derived : Base() {
    override fun greet() {
        super.greet()
    }
}
