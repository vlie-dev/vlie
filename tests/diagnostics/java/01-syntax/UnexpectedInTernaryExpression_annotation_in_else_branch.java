//! verdict: javac 25.0.5 reject h=76434450344a1871 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:28 compiler.err.illegal.start.of.expr@2:40
class C { int m() { return x ? 1 : @Bar; } }
                                // ^ J01056 annotation-in-else-branch
//~^^ J06004
