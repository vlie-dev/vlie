//! verdict: javac 25.0.5 reject h=b94ce744fee1d1a9 compiler.err.finally.without.try@2:26
class Foo { void bar() { finally { System.out.println("done"); } } }
                      // ^^^^^^^ J01070 finally-as-statement
