//! expect: none
//! verdict: javac 27.0.1.1 accept h=b622c861785502df
class T { int f(Object o) { return switch (o) { case Integer i -> i; case String s -> s.length(); default -> 0; }; } }
