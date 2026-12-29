//! verdict: javac 27.0.1.1 reject h=7c2cc5278699027e compiler.err.else.without.if@2:44
class Foo { void f(boolean a) { if (a) {}; else {} } }
//                                         ^^^^ J01071 else-after-empty-statement
