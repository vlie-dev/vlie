//! verdict: javac 27.0.1.1 reject h=7fd1d680bc443af6 compiler.err.expected@2:48 compiler.err.illegal.start.of.expr@2:49 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:51 compiler.err.expected@2:54
class Foo { void bar() { for (int i = 0; i < 10 : i++) { } } }
                                             // ^ J01032 colon-in-basic-for
