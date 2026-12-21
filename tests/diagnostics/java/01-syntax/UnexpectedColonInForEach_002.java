//! verdict: javac 25.0.5 reject h=8738604b1f29418c compiler.err.expected@2:47 compiler.err.illegal.start.of.expr@2:48 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:50 compiler.err.expected@2:53
class Foo { void bar() { for (int i = 0; i < 5 : i--) { } } }
                                            // ^ J01032 colon-in-basic-for
