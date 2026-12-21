//! tests: J11001 explicit-type-arguments-matching-arity
//! expect: none
//! verdict: javac 25.0.5 accept h=d5a60136bc2bcdef
class A { <T> void m(T x) {} void f() { this.<String>m("ok"); } }
