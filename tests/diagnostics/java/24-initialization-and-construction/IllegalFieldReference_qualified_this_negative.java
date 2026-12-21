//! tests: J24001 qualified-forward-reference
//! expect: none
//! verdict: javac 25.0.5 accept h=731d462161ad164b
class A { int x = this.y; int y = 1; }
