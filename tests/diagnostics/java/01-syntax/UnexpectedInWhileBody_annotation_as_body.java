//! verdict: javac 27.0.1.1 reject h=be238de4528a0847 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:46 compiler.err.illegal.start.of.type@2:55
class Foo { void bar(int x) { while (x > 0) @Annotate } }
                                         // ^ J01051 annotation-as-body
//                                           ^ J06007
