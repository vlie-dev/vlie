//! verdict: kotlinc 2.4.20 reject h=5e9ff0b23b680a22 INVISIBLE_REFERENCE@8:23
//! tests: K04002 invisible-private-from-other-class
class A {
    private val secret: Int = 0
}

class B {
    fun use(a: A) = a.secret
                   // ^^^^^^ K04002
}
