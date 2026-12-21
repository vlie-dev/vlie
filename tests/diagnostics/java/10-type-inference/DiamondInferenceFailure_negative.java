//! tests: J10001 generic-class
//! expect: none
//! verdict: javac 25.0.5 accept h=703c9f3749a975f9
class Box<T> { Box(T x) {} }
class A { void f() { Box<String> b = new Box<>("ok"); Foo c = new Foo(); } }
class Foo {}
