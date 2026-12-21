//! verdict: javac 25.0.5 reject h=d3e27b4ce258ba4f compiler.err.illegal.combination.of.modifiers@2:45 compiler.warn.strictfp@2:45
abstract class Foo { abstract strictfp void f(); }
                           // ^^^^^^^^ J02014 abstract-strictfp-method
//~^^ J02017 strictfp-on-method
