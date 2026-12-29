//! tests: J08001 unboxing-type-variable
//! expect: none
//! verdict: javac 25.0.5 accept h=385294cd52b5d11b
class A<T extends Integer> { void m(T p) { long l = p; int i = p; } }
