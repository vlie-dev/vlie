//! tests: J08001 primitive-conditional
//! expect: none
//! verdict: javac 25.0.5 accept h=45e5ab2f6d2d7005
class T { void f(boolean c) { int x = c ? 1 : 'a'; boolean b = c ? Boolean.TRUE : false; } }
