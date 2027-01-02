//! tests: K13012 empty-vararg
//! tests: K13012 filled-vararg
//! tests: K13012 vararg-without-default
//! verdict: kotlinc 2.5.0 reject h=9ea291e7aa19e2e4 SUPER_CALL_WITH_DEFAULT_PARAMETERS@13:15
open class Base {
    open fun f(x: Int = 1, vararg rest: Int) {}

    open fun g(vararg all: Int) {}
}

class Derived : Base() {
    fun run() {
        super.f(1)
           // ^ K13012 empty-vararg
        super.f(1, 2)
        super.f(1, 2, 3)
        super.g()
    }
}
