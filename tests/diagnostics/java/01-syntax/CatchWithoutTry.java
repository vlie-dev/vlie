//! verdict: javac 27.0.1.1 reject h=36f1d1a63f1eeb08 compiler.err.catch.without.try@2:26
class Foo { void foo() { catch(Exception e) { } } }
                      // ^^^^^ J01069 catch-as-statement
