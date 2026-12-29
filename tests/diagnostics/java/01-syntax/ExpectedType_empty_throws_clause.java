//! verdict: javac 25.0.5 reject h=8b09a93f4687353d compiler.err.expected@2:30
class Foo { void bar() throws { } }
                           // ^ J01007 empty-throws-clause
