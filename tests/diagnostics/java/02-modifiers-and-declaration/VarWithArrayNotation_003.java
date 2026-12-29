//! verdict: javac 27.0.1.1 reject h=f3c7f2898485b024 compiler.err.restricted.type.not.allowed.array@2:26
class Foo { void baz() { var arr[][] = new int[2][2]; } }
                      // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J02003 multi-dimension-brackets-after-name
