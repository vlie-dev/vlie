//! verdict: javac 25.0.5 reject h=dfc5f4a5c9f7269e compiler.err.does.not.override.abstract@2:1 compiler.err.illegal.combination.of.modifiers@2:35 compiler.warn.strictfp@2:35
class Bar { abstract strictfp int compute(); }
                  // ^^^^^^^^ J02014 abstract-strictfp-method
//~^^ J02017 strictfp-on-method
//~^^^ J13008
