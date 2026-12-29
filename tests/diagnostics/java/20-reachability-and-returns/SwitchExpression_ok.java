//! tests: J20006 every-rule-path-yields
//! expect: none
//! verdict: javac 27.0.1.1 accept h=91d09002f6b9ae1d
class T {
  int a(int y) { return switch (y) { case 1 -> 10; default -> 0; }; }
  int b(int y) { return switch (y) { case 1 -> { yield 10; } default -> { yield 0; } }; }
}
