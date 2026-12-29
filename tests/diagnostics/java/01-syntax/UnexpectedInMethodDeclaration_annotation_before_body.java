//! verdict: javac 27.0.1.1 reject h=21f49fca66769484 compiler.err.expected2@2:23 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:25 compiler.err.illegal.start.of.type@2:34 compiler.err.premature.eof@2:39
class Foo { void bar() @Annotate { } }
                    // ^ J01048 annotation-before-body
//                      ^ J06007
//                               ^ J01007
//                                    ^ J01004
