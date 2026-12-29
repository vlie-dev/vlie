//! verdict: javac 27.0.1.1 reject h=13112ef572f12900 compiler.err.illegal.start.of.expr@2:33
class Foo { void bar() { assert @Annotate x > 0; } }
                             // ^ J01046 annotation-before-condition
//~^^ J06004
