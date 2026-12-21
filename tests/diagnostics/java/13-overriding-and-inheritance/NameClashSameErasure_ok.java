//! tests: J13009 different-erasure
//! expect: none
//! verdict: javac 25.0.5 accept h=f8c3fdbf747b6d43
class Box<T> {} class C { void f(Box<String> x) {} void f(int n) {} }
