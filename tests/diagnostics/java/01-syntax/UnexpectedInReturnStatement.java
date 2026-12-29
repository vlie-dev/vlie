//! verdict: javac 27.0.1.1 reject h=d457e0920bb1ff56 compiler.err.illegal.start.of.expr@2:32
class Foo { int bar() { return @Annotate 5; } }
                            // ^ J01043 annotation-before-value
