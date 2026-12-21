//! verdict: javac 25.0.5 reject h=f56fca99aa62a943 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:37
class C { int f(int a) { return a + notDeclared; } }
                                 // ^^^^^^^^^^^ J06004 undeclared-name
