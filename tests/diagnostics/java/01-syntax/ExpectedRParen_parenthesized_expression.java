//! verdict: javac 27.0.1.1 reject h=2d5702b3254b1553 compiler.err.expected@2:40
class Foo { void bar() { int x = (1 + 2; } }
                                    // ^ J01002 parenthesized-expression
