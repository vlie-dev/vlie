//! verdict: javac 27.0.1.1 reject h=56e7fef605e0b288 compiler.err.void.not.allowed.here@2:22
class Foo { void foo(void x) {} }
                  // ^^^^ J01072 void-parameter
