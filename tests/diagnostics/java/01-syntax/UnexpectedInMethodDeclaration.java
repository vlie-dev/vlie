//! verdict: javac 27.0.1.1 reject h=e90a8c558a261009 compiler.err.expected2@2:23 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:25 compiler.err.illegal.start.of.type@2:34 compiler.err.premature.eof@2:39
class Foo { void bar() @Annotate { } }
                    // ^ J01048 annotation-before-body
