//! tests: J01105 type-pattern-with-binding
//! expect: none
//! verdict: javac 25.0.5 accept h=b277e3b85c083955
class Near { int f(Object o) { return switch (o) { case String s -> s.length(); default -> 0; }; } }
