//! verdict: javac 27.0.1.1 reject h=a4e3befe3303047b compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:22 compiler.err.not.stmt@2:25 compiler.err.illegal.start.of.type@2:34 compiler.err.not.stmt@2:39
class C { void m() { Map<String, 456> x; } }
                              // ^^^ J01060 number-as-later-type-argument
//~^^ J06007
