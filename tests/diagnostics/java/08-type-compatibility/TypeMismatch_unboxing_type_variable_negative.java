//! tests: J08001 unboxing-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=385294cd52b5d11b
class A<T extends Integer> { void m(T p) { long l = p; int i = p; } }
