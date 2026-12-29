//! verdict: javac 27.0.1.1 reject h=17339d2e4f1be7c4 compiler.err.illegal.start.of.expr@2:26
class Foo { void bar() { = 5; } }
                      // ^ J01007 statement-starting-with-equals
