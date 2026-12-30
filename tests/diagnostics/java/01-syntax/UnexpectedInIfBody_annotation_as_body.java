//! verdict: javac 27.0.1.1 reject h=979d7daf55fb8be2 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:43 compiler.err.illegal.start.of.type@2:52
class Foo { void bar(int x) { if (x > 0) @Annotate } }
                                      // ^ J01050 annotation-as-body
//                                        ^ J06007
