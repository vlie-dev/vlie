//! tests: J01031 constant-case-label
//! expect: none
//! verdict: javac 25.0.5 accept h=ad1c63f983f3241f
class Near { void f(int x) { switch (x) { case 1: break; default: break; } } }
