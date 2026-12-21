//! verdict: javac 25.0.5 reject h=9130d7a2f97f166d compiler.err.illegal.combination.of.modifiers@2:49
abstract class Foo { abstract synchronized void f(); }
                           // ^^^^^^^^^^^^ J02013 abstract-synchronized-method
