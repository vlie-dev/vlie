//! verdict: javac 27.0.1.1 reject h=f62ed669c40ceb5a compiler.err.illegal.start.of.expr@2:26 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:29
class Foo { void bar() { >> x; } }
                      // ^^ J01028 shift-operator
