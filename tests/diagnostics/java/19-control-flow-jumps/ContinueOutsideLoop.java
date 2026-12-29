//! verdict: javac 27.0.1.1 reject h=ac4d0a364fc741a9 compiler.err.cont.outside.loop@2:26
class Foo { void foo() { continue; } }
                      // ^^^^^^^^^ J19003 no-enclosing-loop
