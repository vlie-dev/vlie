//! verdict: javac 27.0.1.1 reject h=c5d020ef49e20eca compiler.err.does.not.override.abstract@2:1 compiler.err.illegal.combination.of.modifiers@2:33
class Foo { abstract final void f(); }
                  // ^^^^^ J02009 abstract-final-method
//~^^ J13008
