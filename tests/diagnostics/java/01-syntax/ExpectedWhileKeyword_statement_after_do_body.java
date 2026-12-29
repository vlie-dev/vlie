//! verdict: javac 27.0.1.1 reject h=fb300ff23c9b8e78 compiler.err.expected@2:32 compiler.err.illegal.start.of.expr@2:33
class Foo { void bar() { do { } if (true); } }
                            // ^ J01023 statement-after-do-body
