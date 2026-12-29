//! verdict: javac 27.0.1.1 reject h=d5a7272b054cc537 compiler.err.finally.without.try@2:26
class Foo { void foo() { finally { } } }
                      // ^^^^^^^ J01070 finally-as-statement
