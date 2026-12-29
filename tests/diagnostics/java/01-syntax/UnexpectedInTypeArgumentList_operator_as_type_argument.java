//! verdict: javac 27.0.1.1 reject h=a6e921ed8650b1b8 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:22 compiler.err.not.stmt@2:26 compiler.err.illegal.start.of.type@2:27 compiler.err.not.stmt@2:31
class C { void m() { List<++> x; } }
                       // ^^ J01060 operator-as-type-argument
//~^^ J06007
