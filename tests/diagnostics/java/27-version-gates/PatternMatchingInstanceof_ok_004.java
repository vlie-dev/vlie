//! release: 16
//! tests: J27004 at-release-16
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c980fc0a584e45e5
class T { void f(Object o) { if (o instanceof String s) {} } }
