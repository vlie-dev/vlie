//! verdict: javac 25.0.5 reject h=fa5f45760b821fc4 compiler.err.void.not.allowed.here@2:27
class Foo { void g(int a, void b) {} }
                       // ^^^^ J01072 void-parameter
