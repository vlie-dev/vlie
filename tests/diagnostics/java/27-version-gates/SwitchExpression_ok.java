//! expect: none
//! verdict: javac 25.0.5 accept h=4139c0ea2e0ccf75
class T { int f(int x) { return switch (x) { default -> 0; }; } }
