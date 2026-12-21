//! expect: none
class A {
    internal val shared: Int = 0
}

fun use(a: A) = a.shared
