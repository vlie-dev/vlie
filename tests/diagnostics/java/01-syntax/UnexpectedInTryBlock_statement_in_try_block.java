//! tests: J01047 statement-in-try-block
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e9556aeca3d8b9a8
class Near { void f() { try { int x = 1; } finally {} } }
