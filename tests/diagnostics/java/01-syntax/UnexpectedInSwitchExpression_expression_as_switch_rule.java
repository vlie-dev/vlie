//! tests: J01058 expression-as-switch-rule
//! expect: none
//! verdict: javac 25.0.5 accept h=7b3e0ace24e9dbf5
class Near { int f(int x) { return switch (x) { case 1 -> 2; default -> 3; }; } }
