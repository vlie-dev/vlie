//! verdict: javac 25.0.5 reject h=1d792e41d9d048e7 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:46 compiler.err.illegal.start.of.type@2:55
class Foo { void bar(int x) { while (x > 0) @Annotate } }
                                         // ^ J01051 annotation-as-body
