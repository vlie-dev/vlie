//! tests: J24003 field-without-initializer
//! expect: none
//! verdict: javac 25.0.5 accept h=18f9ce237726e14e
class A { int n; A() { n = 2; super(); } }
