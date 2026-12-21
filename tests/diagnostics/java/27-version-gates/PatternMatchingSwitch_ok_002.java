//! expect: none
//! verdict: javac 25.0.5 accept h=b622c861785502df
class T { int f(Object o) { return switch (o) { case Integer i -> i; case String s -> s.length(); default -> 0; }; } }
