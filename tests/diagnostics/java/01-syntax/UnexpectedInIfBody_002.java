//! verdict: javac 25.0.5 reject h=e479f6b9a2f8b37a compiler.err.illegal.start.of.type@2:67
class Foo { void bar(int x) { if (x > 0) @SuppressWarnings("all") } }
                                      // ^ J01050 annotation-as-body
