//! expect: none
//! verdict: javac 25.0.5 accept h=8047ccf1f7a9f447
class T { int f(Object o) { return switch (o) { case String s -> 1; default -> 0; }; } }
