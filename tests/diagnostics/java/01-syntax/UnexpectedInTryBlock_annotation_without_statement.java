//! verdict: javac 27.0.1.1 reject h=9112b6185165c188 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:33 compiler.err.illegal.start.of.type@2:42
class Foo { void bar() { try { @Annotate } finally { } } }
                            // ^ J01047 annotation-without-statement
//                              ^ J06007
