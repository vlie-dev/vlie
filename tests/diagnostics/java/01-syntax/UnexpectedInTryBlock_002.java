//! verdict: javac 25.0.5 reject h=2b3c80d26d3667b4 compiler.err.illegal.start.of.type@2:57
class Foo { void bar() { try { @SuppressWarnings("all") } finally { } } }
                            // ^ J01047 annotation-without-statement
