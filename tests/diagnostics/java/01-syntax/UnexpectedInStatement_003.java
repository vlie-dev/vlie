//! verdict: javac 25.0.5 reject h=af6f5950dce00479 compiler.err.illegal.start.of.expr@2:26 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:30
class Foo { void bar() { >>> x; } }
                      // ^^^ J01028 shift-operator
