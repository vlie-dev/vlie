//! tests: J08001 unboxing-transitive-type-variable
//! expect: none
//! verdict: javac 25.0.5 accept h=9a4a872fafec79f1
class A { <T extends Long, U extends T> void m(U p) { long l = p; } }
