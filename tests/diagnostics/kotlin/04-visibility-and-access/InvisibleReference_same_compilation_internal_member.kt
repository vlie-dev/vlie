//! verdict: kotlinc 2.5.0 accept h=67fe810bdf1aeeb9
//! tests: K04002 same-compilation-internal-member
//! expect: none
class A {
    internal val shared: Int = 0
}

fun use(a: A) = a.shared
