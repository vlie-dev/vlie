//! tests: J01064 yield-with-expression
//! expect: none
//! verdict: javac 27.0.1.1 accept h=62fefa86c0f2e307
class Near { int f(int x) { return switch (x) { default -> { yield 1; } }; } }
