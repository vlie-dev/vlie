//! tests: J05002 same-name-in-different-bodies
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7dd72b60b1607743
class A {
    class Inner {}
}
class B {
    class Inner {}
}
