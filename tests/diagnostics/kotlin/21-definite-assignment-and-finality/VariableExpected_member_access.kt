//! tests: K21003 member-access
//! expect: none
class A {
    var b: Int = 0
}

fun f(a: A) {
    a.b = 1
}
