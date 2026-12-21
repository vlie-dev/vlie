//! verdict: javac 25.0.5 reject h=6558c2267f479f68 compiler.err.expected@2:47 compiler.err.illegal.start.of.expr@2:48 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:50 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:54 compiler.err.expected@2:59
class Foo { void bar() { for (int i = 0; i < 3 : i = i + 1) { } } }
                                            // ^ J01032 colon-in-basic-for
