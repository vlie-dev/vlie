//! tests: J01072 method-return-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c0136a0f2f7a881d
class Foo { void f() {} Class<?> c = void.class; }
