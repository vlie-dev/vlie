//! verdict: kotlinc 2.4.20 reject h=a94cc39ce3997726 INVISIBLE_REFERENCE@7:19
//! tests: K04002 invisible-private-via-param
class A {
    private val secret: Int = 0
}

fun use(a: A) = a.secret
               // ^^^^^^ K04002
