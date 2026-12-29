//! tests: J08005 class-and-interface
//! expect: none
//! verdict: javac 27.0.1.1 accept h=80c4ef4743561fd0
class A {} class T { boolean f(A a, Runnable r) { return a == r; } }
