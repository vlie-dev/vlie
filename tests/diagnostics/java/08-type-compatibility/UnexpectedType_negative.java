//! tests: J08006 static-member-receiver
//! expect: none
//! verdict: javac 25.0.5 accept h=200f3efa440c554a
class Foo { static int V = 1; }
class A { int f() { return Foo.V; } }
