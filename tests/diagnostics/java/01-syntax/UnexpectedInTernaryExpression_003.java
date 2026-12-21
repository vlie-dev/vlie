//! verdict: javac 25.0.5 reject h=56666a13997e60af compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:28 compiler.err.illegal.start.of.expr@2:42 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:44
class C { int m() { return a ? @Override : b; } }
                            // ^ J01056 annotation-in-then-branch
//~^^ J06004
//~^^^ J06004
