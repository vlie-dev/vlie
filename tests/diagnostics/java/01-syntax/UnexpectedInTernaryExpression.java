//! verdict: javac 27.0.1.1 reject h=6ff90bbe509ff4f8 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:28 compiler.err.illegal.start.of.expr@2:37 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:39
class C { int m() { return a ? @Foo : b; } }
                            // ^ J01056 annotation-in-then-branch
//~^^ J06004
//~^^^ J06004
