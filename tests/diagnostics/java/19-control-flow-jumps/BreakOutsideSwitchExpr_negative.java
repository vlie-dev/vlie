//! tests: J19002 break-from-loop-inside-switch-expression
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cc45ca4e3175be3b
class Foo { int f(int x) { return switch (x) { case 1 -> { for (;;) { break; } yield 1; } default -> 0; }; } }
