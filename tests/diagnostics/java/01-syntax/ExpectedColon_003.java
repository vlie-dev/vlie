//! verdict: javac 25.0.5 reject h=9f7eeb8cfb7c9b1b compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:34 compiler.err.expected@2:42
class Foo { void bar() { int y = flag ? 1 2; } }
                                      // ^ J01009 missing-conditional-colon
//~^^ J06004
