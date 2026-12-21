//! verdict: javac 25.0.5 reject h=f6e1939524d627c3 compiler.err.catch.without.try@2:26
class Foo { void baz() { catch(Throwable t) { t.printStackTrace(); } } }
                      // ^^^^^ J01069 catch-as-statement
