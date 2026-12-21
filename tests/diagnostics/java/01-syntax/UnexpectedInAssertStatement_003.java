//! verdict: javac 25.0.5 reject h=32ccd4f4c563eb92 compiler.err.illegal.start.of.expr@2:33
class Foo { void bar() { assert @Override x > 0; } }
                             // ^ J01046 annotation-before-condition
//~^^ J06004
