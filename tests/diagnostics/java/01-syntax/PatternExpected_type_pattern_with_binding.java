//! tests: J01105 type-pattern-with-binding
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b277e3b85c083955
class Near { int f(Object o) { return switch (o) { case String s -> s.length(); default -> 0; }; } }
