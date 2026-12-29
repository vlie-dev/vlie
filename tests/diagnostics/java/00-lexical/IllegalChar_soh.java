//! tests: J00002 ignorable-in-identifier
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d8e0245257eadbf6
class A { int a\u0001b; }
