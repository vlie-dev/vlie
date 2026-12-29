//! tests: J01008 complete-initializer
//! expect: none
//! verdict: javac 25.0.5 accept h=87d6971cc3a7cccc
class Near { int x = 1 + 2; void f() { x = -1; } }
