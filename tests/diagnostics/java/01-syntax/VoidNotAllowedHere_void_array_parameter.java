//! verdict: javac 27.0.1.1 reject h=c243dee2bfbd6754 compiler.err.void.not.allowed.here@2:20 compiler.err.expected@2:24 compiler.err.expected3@2:26
class Foo { void f(void[] a) {} }
//                     ^ J01072 void-array-parameter
