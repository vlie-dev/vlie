//! tests: J10002 agreeing-equality-bounds
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e15f77d378ceb878
class A {} class Box<U> {} class T { <X> void g(Box<X> p, Box<X> q) {} void f(Box<A> a, Box<A> b) { g(a, b); } }
