//! verdict: javac 27.0.1.1 reject h=a868f37cdff8ef2b compiler.err.illegal.start.of.type@2:29
class Foo { void foo(int x, 123) { } }
                         // ^^^ J01045 number-as-parameter
