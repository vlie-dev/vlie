//! release: 21
//! tests: J27006 at-release-21
//! expect: none
//! verdict: javac 27.0.1.1 accept h=21c531eb97d88ee5
class T { int f(Object o) { return switch (o) { case String s -> 1; default -> 0; }; } }
