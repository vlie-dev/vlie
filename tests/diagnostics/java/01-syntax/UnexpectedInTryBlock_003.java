//! verdict: javac 25.0.5 reject h=b528036e2b173c5d compiler.err.illegal.start.of.type@2:44
class Foo { void bar() { try { @Deprecated } finally { } } }
                            // ^ J01047 annotation-without-statement
