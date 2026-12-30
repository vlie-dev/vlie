//! tests: J21001 assigned-when-condition-true
//! expect: none
//! verdict: javac 27.0.1.1 accept h=83f9b47ab9eb2218
class T { int f(boolean b) { int x; if (b && (x = 1) > 0) return x; return 0; } }
