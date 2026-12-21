//! tests: J13004 covariant-return
//! expect: none
//! verdict: javac 25.0.5 accept h=45f0dbb3129d6fa1
class P {} class Q extends P {} class A { P f() { return null; } } class B extends A { Q f() { return null; } }
