//! tests: J19004 continue-in-loop-inside-switch-expression
//! expect: none
//! verdict: javac 27.0.1.1 accept h=53ec30aaab6dc5f4
class Foo { int f(int x) { return switch (x) { case 1 -> { for (int i = 0; i < 2; i++) { continue; } yield 1; } default -> 0; }; } }
