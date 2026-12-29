//! verdict: javac 27.0.1.1 reject h=088a04368829bb47 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:42 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:47 compiler.err.illegal.start.of.type@2:50
class C { void m(Object o) { Object x = (A & @Foo) o; } }
                                          // ^ J01063 annotation-after-ampersand
//~^^ J06007
