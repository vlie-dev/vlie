//! verdict: javac 25.0.5 reject h=0d6f7cc792e2c402 compiler.err.illegal.start.of.expr@2:35
class Foo { Object bar() { return @Override null; } }
                               // ^ J01043 annotation-before-value
