//! verdict: javac 25.0.5 reject h=c5cd1c20cac8c3e2 compiler.err.does.not.override.abstract@2:1 compiler.err.illegal.combination.of.modifiers@2:39
class Bar { abstract synchronized int compute(); }
                  // ^^^^^^^^^^^^ J02013 abstract-synchronized-method
//~^^ J13008
