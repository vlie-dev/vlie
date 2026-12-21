//! expect: none
//! verdict: javac 25.0.5 accept h=a352a427be3a4090
class T { String f(Object o) { return switch (o) { case String s when s.isEmpty() -> "empty"; case String s -> "str"; default -> "other"; }; } }
