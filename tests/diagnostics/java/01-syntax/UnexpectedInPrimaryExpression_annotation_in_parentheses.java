//! verdict: javac 25.0.5 reject h=f3c03310f4ab57e6 compiler.err.illegal.start.of.expr@2:31
class C { void m() { int x = (@A + 1); } }
                           // ^ J01059 annotation-in-parentheses
