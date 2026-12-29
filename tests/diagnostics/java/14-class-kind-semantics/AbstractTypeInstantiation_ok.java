//! tests: J14008 anonymous-subclass
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6c3a48d37488a3b1
abstract class Shape {} class T { Object o = new Shape() {}; Object r = new Runnable() { public void run() {} }; }
