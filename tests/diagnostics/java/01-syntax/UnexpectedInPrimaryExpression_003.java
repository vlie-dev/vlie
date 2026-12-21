//! verdict: javac 25.0.5 reject h=f271ff5d42149dda compiler.err.illegal.start.of.expr@2:31
class C { void m() { int x = (@Override + 1); } }
                           // ^ J01059 annotation-in-parentheses
