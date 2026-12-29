//! verdict: javac 27.0.1.1 reject h=e2e98a9b601799fd compiler.err.illegal.start.of.type@2:29
class Foo { void foo(int x, ++) { } }
                         // ^^ J01045 operator-as-parameter
