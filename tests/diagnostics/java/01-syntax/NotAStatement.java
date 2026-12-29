//! verdict: javac 27.0.1.1 reject h=412cef4bb749262a compiler.err.not.stmt@2:28
class Foo { void foo() { 1 + 2; } }
                      // ^^^^^^ J01073 binary-expression
