//! release: 14
//! tests: J27005 at-release-14
//! expect: none
//! verdict: javac 25.0.5 accept h=4966d6cb9dcdf685
class T { int f(int x) { return switch (x) { case 1 -> 1; default -> 0; }; } }
