//! verdict: javac 25.0.5 reject h=2d363dd5ee75349d compiler.err.illegal.start.of.expr@2:32
class Foo { int bar() { return @SuppressWarnings("all") 5; } }
                            // ^ J01043 annotation-before-value
