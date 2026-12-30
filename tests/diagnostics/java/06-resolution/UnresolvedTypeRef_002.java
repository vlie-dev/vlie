//! verdict: javac 27.0.1.1 reject h=f6badb721e5e1c94 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:35
class C { Object f() { return new NoSuchType(); } }
                           //     ^^^^^^^^^^ J06007 unknown-type-in-new
