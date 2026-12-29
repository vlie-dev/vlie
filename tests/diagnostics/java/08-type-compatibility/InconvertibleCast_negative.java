//! tests: J08007 non-final-class-to-interface
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9a4020ec02557bb8
class A {} class T { Runnable f(A a) { return (Runnable) a; } }
