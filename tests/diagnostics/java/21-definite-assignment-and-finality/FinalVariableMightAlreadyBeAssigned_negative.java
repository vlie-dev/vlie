//! tests: J21002 assigned-once-per-branch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=71edc308d14194fd
class T { int f(boolean c) { final int x; if (c) x = 1; else x = 2; return x; } }
