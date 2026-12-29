//! verdict: javac 27.0.1.1 reject h=9130d7a2f97f166d compiler.err.illegal.combination.of.modifiers@2:49
abstract class Foo { abstract synchronized void f(); }
                           // ^^^^^^^^^^^^ J02013 abstract-synchronized-method
