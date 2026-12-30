//! verdict: javac 27.0.1.1 reject h=0a29e134f878cb3c compiler.err.illegal.start.of.expr@2:38
class Foo { void bar() { int x = 1 + ; } }
                                  // ^ J01008 missing-right-operand
