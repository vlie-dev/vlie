//! verdict: javac 25.0.5 reject h=c05d391dff88408d compiler.err.illegal.start.of.type@2:70
class Foo { void bar(int x) { while (x > 0) @SuppressWarnings("all") } }
                                         // ^ J01051 annotation-as-body
