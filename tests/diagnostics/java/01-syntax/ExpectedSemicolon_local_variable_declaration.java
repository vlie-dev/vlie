//! verdict: javac 27.0.1.1 reject h=f4fca04c1c3f6ccf compiler.err.expected@2:36
class Foo { void bar() { int y = 10 } }
                                // ^ J01001 local-variable-declaration
