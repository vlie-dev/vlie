//! tests: J01097 primitive-receiver
//! verdict: javac 25.0.5 reject h=9c0b60245537097c compiler.err.incorrect.receiver.type@3:18
class C { void f(int this) {} } //~ J01097 primitive-receiver
