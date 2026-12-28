//! tests: K13012 omitted-default
//! verdict: kotlinc 2.4.20 reject h=bdcc931ef351c100 SUPER_CALL_WITH_DEFAULT_PARAMETERS@9:15
open class A {
    open fun f(x: Int = 5) {}
}

class B : A() {
    override fun f(x: Int) {
        super.f()
           // ^ K13012
    }
}
