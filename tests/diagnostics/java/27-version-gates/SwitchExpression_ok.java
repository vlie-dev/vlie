//! expect: none
//! verdict: javac 27.0.1.1 accept h=4139c0ea2e0ccf75
class T { int f(int x) { return switch (x) { default -> 0; }; } }
