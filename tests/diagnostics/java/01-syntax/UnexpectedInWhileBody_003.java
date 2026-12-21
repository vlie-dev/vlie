//! verdict: javac 25.0.5 reject h=6d318f8eadb53f1b compiler.err.illegal.start.of.type@2:57
class Foo { void bar(int x) { while (x > 0) @Deprecated } }
                                         // ^ J01051 annotation-as-body
