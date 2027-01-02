//! tests: K13012 overloads-with-defaults
//! tests: K13012 overload-of-argument-type
//! verdict: kotlinc 2.5.0 reject h=3835782db41cdd82 SUPER_CALL_WITH_DEFAULT_PARAMETERS@16:15
open class Base {
    open fun f(x: Int = 1) {}

    open fun f(x: Int = 1, y: Int = 2) {}

    open fun g(x: Int, y: Int = 2) {}

    open fun g(vararg x: String) {}
}

class Derived : Base() {
    fun run() {
        super.f()
           // ^ K13012 overloads-with-defaults
        super.g("")
    }
}
