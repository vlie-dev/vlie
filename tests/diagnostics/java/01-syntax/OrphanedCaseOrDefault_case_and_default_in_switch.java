//! tests: J01076 case-and-default-in-switch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ad1c63f983f3241f
class Near { void f(int x) { switch (x) { case 1: break; default: break; } } }
