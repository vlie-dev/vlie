//! tests: K04002 invisible-private-through-inferred-receiver
//! verdict: kotlinc 2.4.20 reject h=f3c9dc840ad1f634 INVISIBLE_REFERENCE@9:7
class A {
    private val secret: Int = 0
}

fun use(a: A) {
    val b = a
    b.secret
   // ^^^^^^ K04002
}
