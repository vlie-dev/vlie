//! verdict: javac 27.0.1.1 reject h=590939e0de9e0551 compiler.err.illegal.start.of.expr@2:26 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:29
class Foo { void bar() { >> x; } }
                      // ^^ J01028 shift-operator
//                          ^ J06004
