//! verdict: javac 27.0.1.1 reject h=d3eda2a571703e13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:22 compiler.err.not.stmt@2:26 compiler.err.illegal.start.of.type@2:27 compiler.err.not.stmt@2:32
class C { void m() { List<123> x; } }
                       // ^^^ J01060 number-as-type-argument
//~^^ J06007
