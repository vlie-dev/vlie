//! tests: J01008 complete-initializer
//! expect: none
//! verdict: javac 27.0.1.1 accept h=87d6971cc3a7cccc
class Near { int x = 1 + 2; void f() { x = -1; } }
