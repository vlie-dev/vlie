//! verdict: javac 25.0.5 reject h=5fe476465e4823fd compiler.err.expected@2:32
class Foo { void bar() { do { } (true); } }
                            // ^ J01023 parenthesis-after-do-body
