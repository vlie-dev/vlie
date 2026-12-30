//! verdict: javac 27.0.1.1 reject h=6fc449a223056ad0 compiler.err.illegal.combination.of.modifiers@2:32
class Foo { final volatile int x; }
               // ^^^^^^^^ J02009 final-volatile-field
