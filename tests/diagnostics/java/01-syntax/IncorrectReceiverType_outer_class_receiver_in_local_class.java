//! tests: J01097 outer-class-receiver-in-local-class
//! verdict: javac 27.0.1.1 reject h=f46f359c09fe4a43 compiler.err.incorrect.receiver.type@3:43
class Outer { void m() { class L { void f(Outer this) {} } } } //~ J01097 outer-class-receiver-in-local-class
