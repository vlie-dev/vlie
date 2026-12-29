//! verdict: kotlinc 2.4.20 accept h=c88be2ac59e0cba3
//! tests: K04002 visible-public-member
//! expect: none
class A {
    val visible: Int = 0
}

fun use(a: A) = a.visible
