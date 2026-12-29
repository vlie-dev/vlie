//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 reject h=e13b73b0399a0147 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.illegal.combination.of.modifiers@5:28 compiler.err.illegal.combination.of.modifiers@6:26
abstract class Actions {
    abstract strictfp void act(); //~ J02014 abstract-strictfp-method
    native strictfp void run(); //~ J02009 native-strictfp-method
}
