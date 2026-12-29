//! verdict: javac 27.0.1.1 reject h=e753d94e389655f7 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:42 compiler.err.illegal.start.of.expr@2:48 compiler.err.expected@2:49 compiler.err.not.stmt@2:50
class C { void m(Object o) { Object x = (A & ++) o; } }
                                          // ^^ J01063 operator-after-ampersand
//~^^ J06007
