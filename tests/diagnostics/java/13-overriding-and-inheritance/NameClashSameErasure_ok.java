//! tests: J13009 different-erasure
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f8c3fdbf747b6d43
class Box<T> {} class C { void f(Box<String> x) {} void f(int n) {} }
