//! tests: J08001 capture-dependent-upper-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9cff38f13a0d742f
class C<X extends Y, Y extends String> { X get() { return null; } } class A { String n(C<?, ?> a) { return a.get(); } }
