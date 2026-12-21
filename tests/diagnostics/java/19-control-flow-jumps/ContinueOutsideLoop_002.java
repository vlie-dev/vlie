//! verdict: javac 25.0.5 reject h=feb1daf1d2c7c9c0 compiler.err.cont.outside.loop@2:38
class Foo { void bar() { if (true) { continue; } } }
                                  // ^^^^^^^^^ J19003 no-enclosing-loop
