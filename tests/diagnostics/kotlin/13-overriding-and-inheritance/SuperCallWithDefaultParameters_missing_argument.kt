//! tests: K13012 missing-argument
//! tests: K13012 missing-argument-without-default
//! verdict: kotlinc 2.5.0 reject h=29278477356bd8ba NO_VALUE_FOR_PARAMETER@12:15 SUPER_CALL_WITH_DEFAULT_PARAMETERS@12:15 NO_VALUE_FOR_PARAMETER@15:15
open class Base {
    open fun f(x: Int, y: Int = 2) {}

    open fun g(x: Int) {}
}

class Derived : Base() {
    fun run() {
        super.f()
           // ^ K13012 missing-argument
//      ^ K11002
        super.g() //~ K11002
    }
}
