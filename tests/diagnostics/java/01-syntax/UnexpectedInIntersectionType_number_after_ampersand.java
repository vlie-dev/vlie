//! verdict: javac 27.0.1.1 reject h=4660bc985cfa2bb4 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:42 compiler.err.expected@2:50 compiler.err.not.stmt@2:51
class C { void m(Object o) { Object x = (A & 123) o; } }
                                          // ^^^ J01063 number-after-ampersand
//~^^ J06007
