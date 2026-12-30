//! verdict: javac 27.0.1.1 reject h=fcb39e9d01a883f4 compiler.err.var.might.already.be.assigned@2:58
class T { void f(boolean c) { final int x; if (c) x = 1; x = 2; } }
                                                      // ^^^^^ J21002 assigned-after-conditional-assignment
