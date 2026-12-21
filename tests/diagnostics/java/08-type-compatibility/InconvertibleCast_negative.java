//! tests: J08007 non-final-class-to-interface
//! expect: none
//! verdict: javac 25.0.5 accept h=9a4020ec02557bb8
class A {} class T { Runnable f(A a) { return (Runnable) a; } }
