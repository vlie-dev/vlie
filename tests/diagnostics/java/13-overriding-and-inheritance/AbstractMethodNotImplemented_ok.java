//! tests: J13008 method-implemented
//! expect: none
//! verdict: javac 25.0.5 accept h=baaa13cdd139acdd
interface I { void run(); } class C implements I { public void run() {} }
