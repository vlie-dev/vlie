//! tests: J10001 generic-class-in-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e024e02c575a03ae
class Box<T> { Box(T x) {} }
class Wrapper { Wrapper(Object a, Box<String> b) {} }
class A { void f() { new Wrapper(1, new Box<>("ok")); } }
