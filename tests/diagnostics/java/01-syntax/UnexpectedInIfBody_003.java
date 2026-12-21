//! verdict: javac 25.0.5 reject h=6290492b43924573 compiler.err.illegal.start.of.type@2:54
class Foo { void bar(int x) { if (x > 0) @Deprecated } }
                                      // ^ J01050 annotation-as-body
