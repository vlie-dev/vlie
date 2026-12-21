//! verdict: javac 25.0.5 reject h=b4d2bf21f3477b95 compiler.err.cant.resolve.location(compiler.misc.location.1,kindname.variable)@3:34
class Box { int value; }
class D { int g(Box b) { return b.notHere; } }
                             // ^^^^^^^^^ J06006 missing-field-on-source-type
