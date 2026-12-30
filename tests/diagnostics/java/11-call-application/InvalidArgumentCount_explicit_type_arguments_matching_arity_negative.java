//! tests: J11001 explicit-type-arguments-matching-arity
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d5a60136bc2bcdef
class A { <T> void m(T x) {} void f() { this.<String>m("ok"); } }
