//! tests: J14010 class-superclass
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c2192c8e2a5503c2
enum Color { RED } class Base {} class Derived extends Base {} interface I {} class Impl implements I {}
