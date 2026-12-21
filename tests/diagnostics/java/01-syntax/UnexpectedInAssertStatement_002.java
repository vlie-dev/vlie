//! verdict: javac 25.0.5 reject h=c57f57397feeda80 compiler.err.illegal.start.of.expr@2:33
class Foo { void bar() { assert @SuppressWarnings("unused") x > 0; } }
                             // ^ J01046 annotation-before-condition
//~^^ J06004
