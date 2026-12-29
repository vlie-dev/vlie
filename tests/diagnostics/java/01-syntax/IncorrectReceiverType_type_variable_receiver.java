//! tests: J01097 type-variable-receiver
//! verdict: javac 27.0.1.1 reject h=2425e07f3f3fddd1 compiler.err.incorrect.receiver.type@3:22
class C { <T> void f(T this) {} } //~ J01097 type-variable-receiver
