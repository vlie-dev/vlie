//! verdict: javac 25.0.5 reject h=ce2d68b61a475849 compiler.err.var.might.already.be.assigned@2:42
class T { void f() { final int x; x = 1; x = 2; } }
                                      // ^^^^^ J21002 assigned-twice-in-sequence
