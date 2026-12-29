//! expect: none
//! verdict: javac 27.0.1.1 accept h=9bfb575d5ac539f4
class T { int f(int x) { return switch (x) { case 1 -> 1; case 2 -> 2; default -> 0; }; } }
