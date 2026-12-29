//! verdict: kotlinc 2.4.20 reject h=b9361e33c1c93b03 INVISIBLE_REFERENCE@8:23
//! tests: K04002 invisible-protected-from-unrelated
open class A {
    protected val guarded: Int = 0
}

class B {
    fun use(a: A) = a.guarded
                   // ^^^^^^^ K04002
}
