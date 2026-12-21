//! verdict: javac 25.0.5 reject h=4b8f8507dfb0239d compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:28
class C { int f() { return missing; } }
                        // ^^^^^^^ J06004 undeclared-name
