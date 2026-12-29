//! tests: J01073 statement-expressions
//! expect: none
//! verdict: javac 27.0.1.1 accept h=92e2bc68b4bd1d9b
class Foo { void f(int x) { x++; --x; x = 1; f(x); new Object(); } }
